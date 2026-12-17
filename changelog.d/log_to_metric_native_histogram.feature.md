The `log_to_metric` transform now supports `type: native_histogram` to convert
cumulative exponential histogram objects into absolute native histogram metrics.
The `prometheus_remote_write` sink can forward these snapshots without converting
their buckets; set `batch.aggregate: false` to preserve every timestamp.

authors: laflechejonathan
