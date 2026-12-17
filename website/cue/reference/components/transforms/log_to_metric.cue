package metadata

components: transforms: log_to_metric: {
	title: "Log to Metric"

	description: """
		Derives one or more metric events from a log event.
		"""

	classes: {
		development:   "stable"
		egress_method: "batch"
		stateful:      false
	}

	features: {
		convert: {}
	}

	support: {
		requirements: []
		warnings:     []
	}

	configuration: generated.components.transforms.log_to_metric.configuration & {
		metrics: type: array: items: type: object: options: field: type: string: examples: [".my_field"]
	}

	input: {
		logs:    true
		metrics: null
		traces:  false
	}

	output: metrics: {
		counter:      output._passthrough_counter
		distribution: output._passthrough_distribution
		gauge:        output._passthrough_gauge
		set:          output._passthrough_set
		histogram:    output._passthrough_histogram
		summary:      output._passthrough_summary
	}

	examples: [
		{
			title: "Counter"
			notes: "This example demonstrates counting HTTP status codes."

			configuration: {
				metrics: [
					{
						type:      "counter"
						field:     "status"
						name:      "response_total"
						namespace: "service"
						tags: {
							status: "{{status}}"
							host:   "{{host}}"
						}
					},
				]
			}

			input: log: {
				host:    "10.22.11.222"
				message: "Sent 200 in 54.2ms"
				status:  200
			}
			output: [{
				metric: {
					kind:      "incremental"
					name:      "response_total"
					namespace: "service"
					tags: {
						status: "200"
						host:   "10.22.11.222"
					}
					counter: {
						value: 1.0
					}
				}
			}]
		},
		{
			title: "Sum"
			notes: "In this example we'll demonstrate computing a sum by computing the total of orders placed, and we are trying the tags expansion feature."

			configuration: {
				metrics: [
					{
						type:               "counter"
						field:              "total"
						name:               "order_total"
						increment_by_value: true
						tags: {
							"*": "{{labels}}"
						}
					},
				]
			}

			input: log: {
				message: "Order placed for $122.20"
				labels: {
					host:     "10.22.11.222"
					hostname: "vector-dev"
				}
				total: 122.2
			}
			output: [{
				metric: {
					kind: "incremental"
					name: "order_total"
					tags: {
						host:     "10.22.11.222"
						hostname: "vector-dev"
					}
					counter: {
						value: 122.2
					}
				}
			}]
		},
		{
			title: "Gauges"
			notes: "In this example we'll demonstrate creating a gauge that represents the current CPU load averages."

			configuration: {
				metrics: [
					{
						type:  "gauge"
						field: "1m_load_avg"
						tags: {
							host: "{{host}}"
						}
					},
					{
						type:  "gauge"
						field: "5m_load_avg"
						tags: {
							host: "{{host}}"
						}
					},
					{
						type:  "gauge"
						field: "15m_load_avg"
						tags: {
							host: "{{host}}"
						}
					},
				]
			}

			input: log: {
				host:           "10.22.11.222"
				message:        "CPU activity sample"
				"1m_load_avg":  78.2
				"5m_load_avg":  56.2
				"15m_load_avg": 48.7
			}
			output: [
				{
					metric: {
						kind: "absolute"
						name: "1m_load_avg"
						tags: {
							host: "10.22.11.222"
						}
						gauge: {
							value: 78.2
						}
					}
				},
				{
					metric: {
						kind: "absolute"
						name: "5m_load_avg"
						tags: {
							host: "10.22.11.222"
						}
						gauge: {
							value: 56.2
						}
					}
				},
				{
					metric: {
						kind: "absolute"
						name: "15m_load_avg"
						tags: {
							host: "10.22.11.222"
						}
						gauge: {
							value: 48.7
						}
					}
				},
			]
		},
		{
			title: "Histogram distribution"
			notes: "This example demonstrates capturing timings in your logs to compute histogram."

			configuration: {
				metrics: [
					{
						type:  "histogram"
						field: "time"
						name:  "time_ms"
						tags: {
							status: "{{status}}"
							host:   "{{host}}"
						}
					},
				]
			}

			input: log: {
				host:    "10.22.11.222"
				message: "Sent 200 in 54.2ms"
				status:  200
				time:    54.2
			}
			output: [{
				metric: {
					kind: "incremental"
					name: "time_ms"
					tags: {
						status: "200"
						host:   "10.22.11.222"
					}
					distribution: {
						samples:   [{value: 54.2, rate: 1}]
						statistic: "histogram"
					}
				}
			}]
		},
		{
			title: "Summary distribution"
			notes: "This example demonstrates capturing timings in your logs to compute summary."

			configuration: {
				metrics: [
					{
						type:  "summary"
						field: "time"
						name:  "time_ms"
						tags: {
							status: "{{status}}"
							host:   "{{host}}"
						}
					},
				]
			}

			input: log: {
				host:    "10.22.11.222"
				message: "Sent 200 in 54.2ms"
				status:  200
				time:    54.2
			}
			output: [{
				metric: {
					kind: "incremental"
					name: "time_ms"
					tags: {
						status: "200"
						host:   "10.22.11.222"
					}
					distribution: {
						samples:   [{value: 54.2, rate: 1}]
						statistic: "summary"
					}
				}
			}]
		},
		{
			title: "Set"
			notes: """
				In this example we'll demonstrate how to use sets. Sets are primarily a StatsD concept
				that represent the number of unique values seen for a given metric.
				The idea is that you pass the unique/high-cardinality value as the metric value
				and the metric store will count the number of unique values seen.
				"""
			configuration: {
				metrics: [
					{
						type:      "set"
						field:     "remote_addr"
						namespace: "{{branch}}"
						tags: {
							host: "{{host}}"
						}
					},
				]
			}

			input: log: {
				host:        "10.22.11.222"
				message:     "Sent 200 in 54.2ms"
				remote_addr: "233.221.232.22"
				branch:      "dev"
			}
			output: [{
				metric: {
					kind:      "incremental"
					name:      "remote_addr"
					namespace: "dev"
					tags: {
						host: "10.22.11.222"
					}
					set: {
						values: ["233.221.232.22"]
					}
				}
			}]
		},
	]

	how_it_works: {
		native_histograms: {
			title: "Cumulative exponential histograms"
			body: """
				Use `type: native_histogram` when the selected log field contains a cumulative
				exponential histogram snapshot. All fields must describe the same snapshot:

				```json
				{
				  "sum": 20.0,
				  "schema": 4,
				  "count": 7,
				  "zero_count": 0,
				  "zero_threshold": 0.0,
				  "positive_spans": [{"offset": 54, "length": 3}],
				  "positive_deltas": [2, -2, 5]
				}
				```

				This producer-independent representation uses Prometheus bucket indices and integer
				count encoding. `sum` is a required finite number and may be negative. `schema`
				is a required integer from -4 through 8; the bucket base is `2^(2^(-schema))`.
				Bucket index `i` covers magnitudes `(base^(i-1), base^i]` on either side of zero.

				`count` is the required total number of observations. It must equal `zero_count`
				plus all decoded positive and negative bucket counts. Counts must be nonnegative
				integers representable as signed 64-bit integers. `zero_count` defaults to 0 and
				`zero_threshold` to 0.0 when absent or null. The threshold must be finite and
				nonnegative; observations in `[-zero_threshold, zero_threshold]` belong to the zero bucket.

				`positive_spans` and `negative_spans` are arrays of objects with integer `offset`
				and `length` fields. The first offset is relative to index zero; subsequent offsets
				are nonnegative gaps after the preceding span. Lengths must be positive unsigned
				32-bit integers; offsets and all bucket indices must fit signed 32-bit integers.

				`positive_deltas` and `negative_deltas` contain signed 64-bit integers. The first
				delta is the first bucket's count. Each subsequent delta is the difference from
				the previous bucket count, including across spans. The arrays must contain exactly
				as many entries as their spans describe. For example, `[2, -2, 5]` represents counts
				`[2, 0, 5]`. Interior zero buckets are preserved. Absent or null arrays are empty.

				Unknown object fields are ignored. Invalid fields, unsupported schemas, inconsistent
				counts, and arithmetic overflow reject the input log through the transform's existing
				error reporting. Use a `remap` transform to adapt other producer formats to this shape.

				Configure the transform using the existing name and tag templates:

				```yaml
				type: log_to_metric
				inputs: [prepare]
				metrics:
				  - type: native_histogram
				    field: histogram
				    name: "{{ metricName }}"
				    tags:
				      "*": "{{ tags }}"
				```

				The output is an absolute native histogram with integer counts and an unknown
				reset hint, allowing the receiver to detect resets. Spans and deltas are preserved
				unchanged. Inputs must be cumulative snapshots, not per-interval counts.

				Forward these metrics with the `prometheus_remote_write` sink. Set
				`batch.aggregate: false` to forward every snapshot with its original timestamp;
				the default aggregation retains only one absolute observation per series in a batch.
				"""
		}

		multiple_metrics: {
			title: "Multiple Metrics"
			body: """
				For clarification, when you convert a single `log` event into multiple `metric`
				events, the `metric` events are not emitted as a single array. They are emitted
				individually, and the downstream components treat them as individual events.
				Downstream components are not aware they were derived from a single log event.
				"""
		}
		reducing: {
			title: "Reducing"
			body: """
				It's important to understand that this transform does not reduce multiple logs
				to a single metric. Instead, this transform converts logs into granular
				individual metrics that can then be reduced at the edge. Where the reduction
				happens depends on your metrics storage. For example, the
				[`prometheus_exporter` sink](\(urls.vector_sinks)/prometheus_exporter) will reduce logs in the sink itself
				for the next scrape, while other metrics sinks will proceed to forward the
				individual metrics for reduction in the metrics storage itself.
				"""
		}
		null_fields: {
			title: "Null Fields"
			body: """
				If the target log `field` contains a `null` value it will ignored, and a metric
				will not be emitted.
				"""
		}
	}
}
