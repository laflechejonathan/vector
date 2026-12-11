use std::{collections::HashMap, net::ToSocketAddrs, ops::Range, time::Duration};

use futures::StreamExt as _;
use prost::Message as _;
use serde_json::Value;
use vector_lib::prometheus::parser::proto;

use super::tests::*;
use crate::{
    SourceSender,
    config::{SinkConfig as _, SinkContext, SourceConfig as _, SourceContext},
    event::{Event, EventStatus, metric::MetricValue},
    sinks::{
        influxdb::test_util::{cleanup_v1, format_timestamp, onboarding_v1, query_v1},
        prometheus::remote_write::config::RemoteWriteConfig,
        util::{HttpEndpoint, test::build_test_server},
    },
    sources::prometheus::PrometheusRemoteWriteConfig,
    test_util::{
        self,
        components::{HTTP_SINK_TAGS, assert_sink_compliance},
        wait_for_tcp,
    },
    tls::{self, TlsConfig},
};

const HTTP_URL: &str = "http://influxdb-v1:8086";
const HTTPS_URL: &str = "https://influxdb-v1-tls:8087";

#[tokio::test]
async fn insert_metrics_over_http() {
    insert_metrics(HTTP_URL).await;
}

#[tokio::test]
async fn insert_metrics_over_https() {
    insert_metrics(HTTPS_URL).await;
}

async fn insert_metrics(url: &str) {
    assert_sink_compliance(&HTTP_SINK_TAGS, async {
        let database = onboarding_v1(url).await;

        let cx = SinkContext::default();

        let config = RemoteWriteConfig {
            endpoint: HttpEndpoint::parse(&format!("{url}/api/v1/prom/write?db={database}"))
                .unwrap(),
            tls: Some(TlsConfig {
                ca_file: Some(tls::TEST_PEM_CA_PATH.into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        let events = create_events(0..5, |n| n * 11.0);

        let (sink, _) = config.build(cx).await.expect("error building config");
        sink.run_events(events.clone()).await.unwrap();

        let result = query(url, &format!("show series on {database}")).await;

        let values = &result["results"][0]["series"][0]["values"];
        assert_eq!(values.as_array().unwrap().len(), 5);

        for event in events {
            let metric = event.into_metric();
            let result = query(
                url,
                &format!(r#"SELECT * FROM "{database}".."{}""#, metric.name()),
            )
            .await;

            let metrics = decode_metrics(&result["results"][0]["series"][0]);
            assert_eq!(metrics.len(), 1);
            let output = &metrics[0];

            match metric.value() {
                MetricValue::Gauge { value } => {
                    assert_eq!(output["value"].as_f64().unwrap(), *value);
                }
                _ => panic!("Unhandled metric value, fix the test"),
            }
            for (tag, value) in metric.tags().unwrap().iter_single() {
                assert_eq!(output[tag], Value::String(value.to_string()));
            }
            let timestamp =
                format_timestamp(metric.timestamp().unwrap(), chrono::SecondsFormat::Millis);
            assert_eq!(output["time"], Value::String(timestamp));
        }

        cleanup_v1(url, &database).await;
    })
    .await;
}

async fn query(url: &str, query: &str) -> Value {
    let result = query_v1(url, query).await;
    let text = result.text().await.unwrap();
    serde_json::from_str(&text).expect("error when parsing InfluxDB response JSON")
}

fn decode_metrics(data: &Value) -> Vec<HashMap<String, Value>> {
    let data = data.as_object().expect("Data is not an object");
    let columns = data["columns"].as_array().expect("Columns is not an array");
    data["values"]
        .as_array()
        .expect("Values is not an array")
        .iter()
        .map(|values| {
            columns
                .iter()
                .zip(values.as_array().unwrap().iter())
                .map(|(column, value)| (column.as_str().unwrap().to_owned(), value.clone()))
                .collect()
        })
        .collect()
}

fn create_events(name_range: Range<i32>, value: impl Fn(f64) -> f64) -> Vec<Event> {
    name_range
        .map(move |num| create_event(format!("metric_{num}"), value(f64::from(num))))
        .collect()
}

/// Exercise a real Prometheus sender and receiver, including the source HTTP decoder and
/// the sink batcher. Capture the sender's request first so the test proves mixed formats and
/// multiple timestamps actually occur together on the wire.
#[tokio::test]
async fn native_histogram_prometheus_pass_through() {
    let client = reqwest::Client::new();
    let timestamp = (chrono::Utc::now().timestamp() - 10) * 1000;
    let mut input = mixed_histogram_request(timestamp, false);
    for series in &mut input.timeseries {
        series.labels.push(proto::Label {
            name: "test_run".into(),
            value: timestamp.to_string(),
        });
    }
    let body = capture_prometheus_native_request(&client, &input).await;
    forward_native_request(&client, body).await;
    assert_prometheus_histogram_samples(&client, &input, timestamp).await;
}

async fn capture_prometheus_native_request(
    client: &reqwest::Client,
    input: &proto::WriteRequest,
) -> bytes::Bytes {
    let address = std::env::var("NATIVE_HISTOGRAM_RECEIVE_ADDRESS")
        .unwrap_or_else(|_| "127.0.0.1:9103".into())
        .to_socket_addrs()
        .unwrap()
        .next()
        .unwrap();
    let (mut requests, trigger, server) = build_test_server(address);
    let capture = tokio::spawn(server);
    wait_for_tcp(address).await;

    let body = snap::raw::Encoder::new()
        .compress_vec(&input.encode_to_vec())
        .unwrap();
    client
        .post(format!("{}/api/v1/write", native_prometheus_url("sender")))
        .header("Content-Type", "application/x-protobuf")
        .header("Content-Encoding", "snappy")
        .header("X-Prometheus-Remote-Write-Version", "0.1.0")
        .body(body)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();

    let body = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let (_, body) = requests.next().await.unwrap();
            let decoded = snap::raw::Decoder::new().decompress_vec(&body).unwrap();
            let request = proto::WriteRequest::decode(decoded.as_slice()).unwrap();
            // Metadata-only requests can arrive separately.
            if request.timeseries.is_empty() {
                continue;
            }
            // Prometheus may emit one TimeSeries entry per timestamp rather than group
            // points with the same labels into one entry. Require both timestamps for
            // every series within this single request, regardless of that layout.
            for expected in &input.timeseries {
                let matching = || {
                    request
                        .timeseries
                        .iter()
                        .filter(|ts| ts.labels == expected.labels)
                };
                assert_eq!(
                    matching().map(|ts| ts.samples.len()).sum::<usize>(),
                    expected.samples.len(),
                    "{request:?}"
                );
                assert_eq!(
                    matching().map(|ts| ts.histograms.len()).sum::<usize>(),
                    expected.histograms.len(),
                    "{request:?}"
                );
            }
            break body;
        }
    })
    .await
    .expect("Prometheus did not send the mixed request");
    drop(trigger);
    capture.await.unwrap().unwrap();

    body
}

async fn forward_native_request(client: &reqwest::Client, body: bytes::Bytes) {
    let (_guard, source_address) = test_util::addr::next_addr();
    let (tx, mut events) = SourceSender::new_test_finalize(EventStatus::Delivered);
    let source: PrometheusRemoteWriteConfig =
        serde_yaml::from_str(&format!("address: {source_address}")).unwrap();
    let source = tokio::spawn(
        source
            .build(SourceContext::new_test(tx, None))
            .await
            .unwrap(),
    );
    wait_for_tcp(source_address).await;
    client
        .post(format!("http://{source_address}/"))
        .header("Content-Type", "application/x-protobuf")
        .header("Content-Encoding", "snappy")
        .body(body)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    // The HTTP source sends all events before completing its response.
    let events = test_util::collect_ready(&mut events);
    assert_ne!(events.len(), 0);
    source.abort();

    let sink: RemoteWriteConfig = serde_yaml::from_str(&format!(
        "endpoint: {}/api/v1/write\nbatch:\n  aggregate: false",
        native_prometheus_url("receiver"),
    ))
    .unwrap();
    let (sink, _) = sink.build(SinkContext::default()).await.unwrap();
    sink.run_events(events).await.unwrap();
}

async fn assert_prometheus_histogram_samples(
    client: &reqwest::Client,
    input: &proto::WriteRequest,
    timestamp: i64,
) {
    for name in [
        "pass_through_latency",
        "pass_through_latency_bucket",
        "pass_through_latency_sum",
        "pass_through_latency_count",
    ] {
        let response: Value = client
            .get(format!(
                "{}/api/v1/query",
                native_prometheus_url("receiver")
            ))
            .query(&[("query", format!(r#"{name}{{test_run="{timestamp}"}}[5m]"#))])
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(response["status"], "success");
        let series = response["data"]["result"].as_array().unwrap();
        assert_eq!(series.len(), if name.ends_with("_bucket") { 2 } else { 1 });
        for series in series {
            let points = series[if name == "pass_through_latency" {
                "histograms"
            } else {
                "values"
            }]
            .as_array()
            .unwrap();
            assert_eq!(
                points.len(),
                2,
                "both timestamps must reach Prometheus: {series}"
            );
            for (i, point) in points.iter().enumerate() {
                assert_eq!(
                    point[0].as_f64().unwrap(),
                    f64::from(u32::try_from(timestamp / 1000).unwrap())
                        + f64::from(u32::try_from(i).unwrap())
                );
            }
            if name == "pass_through_latency" {
                assert_eq!(points[0][1]["count"], "6");
                assert_eq!(points[1][1]["count"], "7");
                assert_eq!(points[0][1]["sum"], "9");
                assert_eq!(points[1][1]["sum"], "10");
            } else {
                let expected = input
                    .timeseries
                    .iter()
                    .find(|ts| {
                        ts.labels
                            .iter()
                            .all(|label| series["metric"][&label.name] == label.value)
                    })
                    .unwrap();
                for (actual, expected) in points.iter().zip(&expected.samples) {
                    assert_eq!(
                        actual[1].as_str().unwrap().parse::<f64>().unwrap(),
                        expected.value
                    );
                }
            }
        }
    }
}

fn native_prometheus_url(role: &str) -> String {
    std::env::var(format!("NATIVE_HISTOGRAM_{}_URL", role.to_uppercase()))
        .unwrap_or_else(|_| format!("http://prometheus-native-{role}:9090"))
}
