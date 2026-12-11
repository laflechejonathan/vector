package metadata

components: sinks: prometheus_remote_write: {
	title: "Prometheus Remote Write"

	classes: {
		delivery:          "at_least_once"
		development:       "beta"
		egress_method:     "batch"
		service_providers: ["AWS"]
		stateful:          true
	}

	features: {
		auto_generated:   true
		acknowledgements: true
		healthcheck: {
			enabled:  true
			uses_uri: true
		}
		send: {
			batch: {
				enabled:      true
				max_events:   1000
				timeout_secs: 1.0
			}
			// TODO Snappy is always enabled
			compression: enabled: false
			encoding: enabled:    false
			proxy: enabled:       true
			request: {
				enabled:                    true
				rate_limit_duration_secs:   1
				rate_limit_num:             5
				retry_initial_backoff_secs: 1
				retry_max_duration_secs:    10
				timeout_secs:               60
				headers:                    true
			}
			tls: {
				enabled:                true
				can_verify_certificate: true
				can_verify_hostname:    true
				enabled_default:        false
				enabled_by_scheme:      true
			}
			to: {
				service: services.prometheus_remote_write

				interface: {
					socket: {
						api: {
							title: "Prometheus remote_write protocol"
							url:   urls.prometheus_remote_write
						}
						direction: "outgoing"
						protocols: ["http"]
						ssl:       "optional"
					}
				}
			}
		}
	}

	support: {
		requirements: []
		warnings: [
			"""
				High cardinality metric names and labels are discouraged by
				Prometheus as they can provide performance and reliability
				problems. You should consider alternative strategies to reduce
				the cardinality. Vector offers a [`tag_cardinality_limit`
				transform](\(urls.vector_transforms)/tag_cardinality_limit)
				as a way to protect against this.
				""",
		]
	}

	configuration: generated.components.sinks.prometheus_remote_write.configuration

	input: {
		logs: false
		metrics: {
			counter:      true
			distribution: true
			gauge:        true
			histogram:    true
			set:          false
			summary:      true
		}
		traces: false
	}

	how_it_works: {
		native_histograms: {
			title: "Native histogram pass-through"
			body: """
				Vector supports Remote Write v1 native histograms with exponential schemas
				from -4 through 8, including integer and floating-point bucket counts.
				Configure the `prometheus_remote_write` sink with `batch.aggregate: false`
				to retain multiple timestamps for the same series. The default aggregation
				keeps only one absolute sample per series in a batch.

				Connect the Remote Write source directly to the Remote Write sink for
				pass-through. Native histogram merging, subtraction, conversion to other
				sink formats, Lua support, custom bucket schemas, and Remote Write v2 are
				not included. Unsupported custom schemas are rejected by the source.
				"""
		}
		duplicate_tag_names: {
			title: "Duplicate tag names"
			body: """
				Multiple tags with the same name are invalid within Prometheus and Prometheus
				will reject a metric with duplicate tag names. When sending a tag with multiple
				values for each name, Vector will only send the last value specified.
				"""
		}
		compression_schemes: {
			title: "Compression schemes"
			body: """
				Officially according to the [Prometheus Remote-Write specification](\(urls.prometheus_remote_write_spec)),
				the only supported compression scheme is [Snappy](\(urls.snappy)). However,
				there are a number of other implementations that do support other schemes. Thus
				Vector also supports using Gzip and Zstd.
				"""
		}
	}
}
