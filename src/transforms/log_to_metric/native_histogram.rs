use vector_lib::event::metric::{
    NativeHistogram, NativeHistogramBuckets, NativeHistogramCount, NativeHistogramResetHint,
    NativeHistogramSpan,
};

use crate::event::Value;

pub(super) fn convert(value: &Value) -> Option<NativeHistogram> {
    let object = value.as_object()?;
    let schema = i32::try_from(object.get("schema")?.as_integer()?).ok()?;
    if !(-4..=8).contains(&schema) {
        return None;
    }
    let declared_count = count(object.get("count")?)?;
    let sum = finite_float(object.get("sum")?)?;
    let zero_count = match object.get("zero_count") {
        None | Some(Value::Null) => 0,
        Some(value) => count(value)?,
    };
    let zero_threshold = match object.get("zero_threshold") {
        None | Some(Value::Null) => 0.0,
        Some(value) => finite_float(value)?,
    };
    if zero_threshold < 0.0 {
        return None;
    }
    let mut total = zero_count;
    let (positive_spans, positive_buckets) = side(
        object.get("positive_spans"),
        object.get("positive_deltas"),
        &mut total,
    )?;
    let (negative_spans, negative_buckets) = side(
        object.get("negative_spans"),
        object.get("negative_deltas"),
        &mut total,
    )?;
    if total != declared_count {
        return None;
    }
    Some(NativeHistogram {
        count: NativeHistogramCount::Integer(declared_count),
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
    u64::try_from(value.as_integer()?).ok()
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

fn optional_array(value: Option<&Value>) -> Option<&[Value]> {
    match value {
        None | Some(Value::Null) => Some(&[]),
        Some(value) => Some(value.as_array()?),
    }
}

fn side(
    spans: Option<&Value>,
    deltas: Option<&Value>,
    total: &mut u64,
) -> Option<(Vec<NativeHistogramSpan>, NativeHistogramBuckets)> {
    let deltas = optional_array(deltas)?;
    let mut output_spans = Vec::new();
    let mut bucket_count = 0usize;
    let mut end = 0i64;
    for value in optional_array(spans)? {
        let span = value.as_object()?;
        let offset = i32::try_from(span.get("offset")?.as_integer()?).ok()?;
        let length = u32::try_from(span.get("length")?.as_integer()?).ok()?;
        if length == 0 || (!output_spans.is_empty() && offset < 0) {
            return None;
        }
        let start = end.checked_add(i64::from(offset))?;
        end = start.checked_add(i64::from(length))?;
        i32::try_from(start).ok()?;
        i32::try_from(end - 1).ok()?;
        bucket_count = bucket_count.checked_add(usize::try_from(length).ok()?)?;
        output_spans.push(NativeHistogramSpan { offset, length });
    }
    if bucket_count != deltas.len() {
        return None;
    }
    let mut previous = 0i64;
    let mut output_deltas = Vec::with_capacity(deltas.len());
    for value in deltas {
        let delta = value.as_integer()?;
        previous = previous.checked_add(delta)?;
        *total = total.checked_add(u64::try_from(previous).ok()?)?;
        output_deltas.push(delta);
    }
    Some((
        output_spans,
        NativeHistogramBuckets::IntegerDeltas(output_deltas),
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
    fn preserves_spans_and_deltas() {
        let histogram = parse(json!({
            "sum": -20.5, "schema": 4, "count": 15,
            "zero_count": 3, "zero_threshold": 0.01,
            "positive_spans": [{"offset": 54, "length": 2}, {"offset": 3, "length": 1}],
            "positive_deltas": [2, -2, 5],
            "negative_spans": [{"offset": -1, "length": 2}],
            "negative_deltas": [4, -3], "future_field": true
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
            vec![
                NativeHistogramSpan {
                    offset: 54,
                    length: 2
                },
                NativeHistogramSpan {
                    offset: 3,
                    length: 1
                },
            ]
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
    fn empty_and_zero_only_histograms() {
        for input in [
            json!({"sum": 0, "schema": -4, "count": 0}),
            json!({"sum": 0, "schema": 8, "count": 0, "zero_count": null,
                "zero_threshold": null, "positive_spans": null, "positive_deltas": [],
                "negative_spans": [], "negative_deltas": null}),
            json!({"sum": 0, "schema": 0, "count": i64::MAX, "zero_count": i64::MAX}),
        ] {
            let histogram = parse(input).unwrap();
            assert_eq!(histogram.count, histogram.zero_count);
            assert_eq!(histogram.zero_threshold, 0.0);
            assert_eq!(histogram.positive_spans, vec![]);
            assert_eq!(histogram.negative_spans, vec![]);
        }
    }

    #[test]
    fn rejects_invalid_fields() {
        for input in [
            json!(null),
            json!([]),
            json!({}),
            json!({"sum": 0, "schema": 0}),
        ] {
            assert!(parse(input).is_none());
        }
        for (field, value) in [
            ("sum", json!("0")),
            ("sum", json!(null)),
            ("schema", json!(-5)),
            ("schema", json!(9)),
            ("schema", json!(0.0)),
            ("count", json!(-1)),
            ("count", json!(0.0)),
            ("count", json!(1)),
            ("zero_count", json!(-1)),
            ("zero_count", json!(true)),
            ("zero_threshold", json!(-0.1)),
            ("zero_threshold", json!("0")),
            ("positive_spans", json!({})),
            ("negative_deltas", json!([0])),
        ] {
            let mut input = json!({"sum": 0, "schema": 0, "count": 0});
            input[field] = value;
            assert!(parse(input.clone()).is_none(), "{input}");
        }
    }

    #[test]
    fn validates_span_indices_and_bucket_counts() {
        for (spans, deltas) in [
            (json!([{"offset": 0, "length": 0}]), json!([])),
            (json!([{"offset": 0, "length": 2}]), json!([0])),
            (json!([{"offset": 0, "length": 1}]), json!([-1])),
            (json!([{"offset": 0, "length": 1}]), json!([1.0])),
            (json!([{"offset": i32::MAX, "length": 2}]), json!([0, 0])),
            (
                json!([{"offset": 0, "length": 1}, {"offset": -1, "length": 1}]),
                json!([0, 0]),
            ),
            (json!([{"offset": 0, "length": 2}]), json!([i64::MAX, 1])),
            (json!([{"offset": 0, "length": 3}]), json!([i64::MAX, 0, 0])),
        ] {
            assert!(
                parse(json!({"sum": 0, "schema": 0, "count": 0,
                "positive_spans": spans, "positive_deltas": deltas}))
                .is_none()
            );
        }
        for offset in [i32::MIN, i32::MAX] {
            assert!(
                parse(json!({"sum": 0, "schema": 0, "count": i64::MAX,
                "negative_spans": [{"offset": offset, "length": 1}],
                "negative_deltas": [i64::MAX]}))
                .is_some()
            );
        }
    }

    #[test]
    fn rejects_nonfinite_numbers() {
        for field in ["sum", "zero_threshold"] {
            for value in [f64::INFINITY, f64::NEG_INFINITY] {
                let mut input: Value =
                    serde_json::from_value(json!({"sum": 0, "schema": 0, "count": 0})).unwrap();
                input
                    .as_object_mut()
                    .unwrap()
                    .insert(field.into(), Value::from(value));
                assert!(convert(&input).is_none());
            }
        }
    }
}
