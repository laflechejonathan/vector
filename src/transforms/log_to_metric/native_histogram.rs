use vector_lib::event::metric::{
    NativeHistogram, NativeHistogramBuckets, NativeHistogramCount, NativeHistogramResetHint,
    NativeHistogramSpan,
};

use crate::event::Value;

const MAX_SAFE_INTEGER: i64 = (1 << 53) - 1;

pub(super) fn convert(value: &Value) -> Option<NativeHistogram> {
    let object = value.as_object()?;
    let schema = i32::try_from(object.get("scale")?.as_integer()?).ok()?;
    if !(-4..=8).contains(&schema) {
        return None;
    }
    let sum = finite_float(object.get("sum")?)?;
    let zero_count = match object.get("zeroCount") {
        None | Some(Value::Null) => 0,
        Some(value) => count(value)?,
    };
    let zero_threshold = match object.get("zeroThreshold") {
        None | Some(Value::Null) => 0.0,
        Some(value) => finite_float(value)?,
    };
    if zero_threshold < 0.0 {
        return None;
    }
    let mut total = zero_count;
    let (positive_spans, positive_buckets) = side(object.get("positive"), &mut total)?;
    let (negative_spans, negative_buckets) = side(object.get("negative"), &mut total)?;

    Some(NativeHistogram {
        count: NativeHistogramCount::Integer(total),
        sum,
        schema,
        zero_threshold,
        zero_count: NativeHistogramCount::Integer(zero_count),
        positive_spans,
        positive_buckets,
        negative_spans,
        negative_buckets,
        reset_hint: NativeHistogramResetHint::Unknown,
    })
}

fn count(value: &Value) -> Option<u64> {
    let count = value.as_integer()?;
    if !(0..=MAX_SAFE_INTEGER).contains(&count) {
        return None;
    }
    u64::try_from(count).ok()
}

#[allow(
    clippy::cast_precision_loss,
    reason = "Histogram sums and thresholds are represented as f64."
)]
fn finite_float(value: &Value) -> Option<f64> {
    let value = match value {
        Value::Integer(value) => *value as f64,
        Value::Float(value) => value.into_inner(),
        _ => return None,
    };
    value.is_finite().then_some(value)
}

fn side(
    value: Option<&Value>,
    total: &mut u64,
) -> Option<(Vec<NativeHistogramSpan>, NativeHistogramBuckets)> {
    let empty = || {
        (
            Vec::new(),
            NativeHistogramBuckets::IntegerDeltas(Vec::new()),
        )
    };
    let Some(value) = value.filter(|value| !matches!(value, Value::Null)) else {
        return Some(empty());
    };
    let object = value.as_object()?;
    let offset = i32::try_from(object.get("offset")?.as_integer()?).ok()?;
    let counts = object.get("bucketCounts")?.as_array()?;
    if counts.is_empty() {
        return Some(empty());
    }
    let length = u32::try_from(counts.len()).ok()?;
    // Input bucket i covers (base^i, base^(i+1)]; Prometheus indexes its upper bound.
    let offset = offset.checked_add(1)?;
    i32::try_from(i64::from(offset) + i64::from(length) - 1).ok()?;
    let mut previous = 0;
    let mut deltas = Vec::with_capacity(counts.len());
    for value in counts {
        let count = count(value)?;
        *total = total.checked_add(count)?;
        let count = i64::try_from(count).ok()?;
        deltas.push(count.checked_sub(previous)?);
        previous = count;
    }
    Some((
        vec![NativeHistogramSpan { offset, length }],
        NativeHistogramBuckets::IntegerDeltas(deltas),
    ))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn parse(value: serde_json::Value) -> Option<NativeHistogram> {
        convert(&serde_json::from_value(value).unwrap())
    }

    #[test]
    fn shifts_indices_and_preserves_zero_buckets() {
        let histogram = parse(json!({
            "sum": -20.5, "scale": 4, "zeroCount": 3, "zeroThreshold": 0.01,
            "positive": {"offset": 53, "bucketCounts": [2, 0, 5]},
            "negative": {"offset": -2, "bucketCounts": [4, 1]},
            "count": 999, "futureField": true
        }))
        .unwrap();
        assert_eq!(histogram.count, NativeHistogramCount::Integer(15));
        assert_eq!(histogram.sum, -20.5);
        assert_eq!(histogram.schema, 4);
        assert_eq!(histogram.zero_count, NativeHistogramCount::Integer(3));
        assert_eq!(histogram.zero_threshold, 0.01);
        assert_eq!(histogram.reset_hint, NativeHistogramResetHint::Unknown);
        assert_eq!(
            histogram.positive_spans,
            vec![NativeHistogramSpan {
                offset: 54,
                length: 3
            }]
        );
        assert_eq!(
            histogram.positive_buckets,
            NativeHistogramBuckets::IntegerDeltas(vec![2, -2, 5])
        );
        assert_eq!(
            histogram.negative_spans,
            vec![NativeHistogramSpan {
                offset: -1,
                length: 2
            }]
        );
        assert_eq!(
            histogram.negative_buckets,
            NativeHistogramBuckets::IntegerDeltas(vec![4, -3])
        );
    }

    #[test]
    fn converts_single_sided_histograms() {
        for side in ["positive", "negative"] {
            let mut input = json!({"sum": 20, "scale": 0});
            input[side] = json!({"offset": 3, "bucketCounts": [2], "futureField": true});
            let histogram = parse(input).unwrap();
            assert_eq!(histogram.count, NativeHistogramCount::Integer(2));
            assert_eq!(
                histogram.positive_spans.len() + histogram.negative_spans.len(),
                1
            );
        }
    }

    #[test]
    fn optional_fields_default_to_zero_or_empty() {
        for input in [
            json!({"sum": 0, "scale": -4}),
            json!({"sum": 0.0, "scale": 8, "zeroCount": null, "zeroThreshold": null,
                "positive": null, "negative": null}),
            json!({"sum": 0, "scale": 0,
                "positive": {"offset": 0, "bucketCounts": []},
                "negative": {"offset": 0, "bucketCounts": []}}),
        ] {
            let histogram = parse(input).unwrap();
            assert_eq!(histogram.count, NativeHistogramCount::Integer(0));
            assert_eq!(histogram.zero_count, NativeHistogramCount::Integer(0));
            assert_eq!(histogram.zero_threshold, 0.0);
            assert_eq!(histogram.positive_spans, vec![]);
            assert_eq!(histogram.negative_spans, vec![]);
            assert_eq!(
                histogram.positive_buckets,
                NativeHistogramBuckets::IntegerDeltas(vec![])
            );
            assert_eq!(
                histogram.negative_buckets,
                NativeHistogramBuckets::IntegerDeltas(vec![])
            );
        }
    }

    #[test]
    fn converts_zero_only_histogram() {
        let histogram =
            parse(json!({"sum": 0, "scale": 0, "zeroCount": MAX_SAFE_INTEGER})).unwrap();
        assert_eq!(
            histogram.count,
            NativeHistogramCount::Integer(MAX_SAFE_INTEGER as u64)
        );
        assert_eq!(histogram.count, histogram.zero_count);
        assert_eq!(histogram.positive_spans, vec![]);
        assert_eq!(histogram.negative_spans, vec![]);
    }

    #[test]
    fn rejects_invalid_fields() {
        for input in [
            json!(null),
            json!([]),
            json!("histogram"),
            json!({}),
            json!({"sum": 0}),
            json!({"scale": 0}),
            json!({"sum": null, "scale": 0}),
            json!({"sum": "20", "scale": 0}),
            json!({"sum": true, "scale": 0}),
            json!({"sum": 0, "scale": null}),
            json!({"sum": 0, "scale": 0.0}),
            json!({"sum": 0, "scale": "0"}),
            json!({"sum": 0, "scale": -5}),
            json!({"sum": 0, "scale": 9}),
            json!({"sum": 0, "scale": i64::MAX}),
        ] {
            assert!(parse(input.clone()).is_none(), "{input}");
        }
        for (field, invalid) in [
            ("zeroCount", json!(-1)),
            ("zeroCount", json!(1.0)),
            ("zeroCount", json!(MAX_SAFE_INTEGER + 1)),
            ("zeroCount", json!("1")),
            ("zeroThreshold", json!(-0.1)),
            ("zeroThreshold", json!("0")),
            ("positive", json!([])),
            ("negative", json!({})),
            ("positive", json!({"offset": 0})),
            ("positive", json!({"bucketCounts": []})),
            ("positive", json!({"offset": null, "bucketCounts": []})),
            ("positive", json!({"offset": 0.0, "bucketCounts": []})),
            ("positive", json!({"offset": i64::MIN, "bucketCounts": []})),
            ("positive", json!({"offset": 0, "bucketCounts": null})),
            ("positive", json!({"offset": 0, "bucketCounts": {}})),
        ] {
            let mut input = json!({"sum": 0, "scale": 0});
            input[field] = invalid;
            assert!(parse(input.clone()).is_none(), "{input}");
        }
        for invalid in [
            json!(-1),
            json!(1.0),
            json!(MAX_SAFE_INTEGER + 1),
            json!("1"),
            json!(null),
            json!(true),
        ] {
            assert!(
                parse(json!({"sum": 0, "scale": 0,
                "positive": {"offset": 0, "bucketCounts": [invalid]}}))
                .is_none()
            );
        }
    }

    #[test]
    fn rejects_nonfinite_numbers() {
        for field in ["sum", "zeroThreshold"] {
            for value in [f64::INFINITY, f64::NEG_INFINITY] {
                let mut input: Value =
                    serde_json::from_value(json!({"sum": 0, "scale": 0})).unwrap();
                input
                    .as_object_mut()
                    .unwrap()
                    .insert(field.into(), Value::from(value));
                assert!(convert(&input).is_none());
            }
        }
    }

    #[test]
    fn checks_bucket_index_and_total_overflow() {
        for offset in [i32::MIN, i32::MAX - 1] {
            assert!(
                parse(json!({"sum": 0, "scale": 0,
                "positive": {"offset": offset, "bucketCounts": [1]}}))
                .is_some()
            );
        }
        for (offset, counts) in [(i32::MAX, vec![1]), (i32::MAX - 1, vec![1, 1])] {
            assert!(
                parse(json!({"sum": 0, "scale": 0,
                "positive": {"offset": offset, "bucketCounts": counts}}))
                .is_none()
            );
        }
        let mut input = json!({"sum": 0, "scale": 0, "zeroCount": 2047,
            "positive": {"offset": 0, "bucketCounts": vec![MAX_SAFE_INTEGER; 2048]}});
        assert_eq!(
            parse(input.clone()).unwrap().count,
            NativeHistogramCount::Integer(u64::MAX)
        );
        input["zeroCount"] = json!(2048);
        assert!(parse(input).is_none());
    }
}
