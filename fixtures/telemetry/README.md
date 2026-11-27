# Local telemetry fixture

`prices.json` assigns the synthetic response model `orders-2026-01` a price of 250 nano-USD per input token and 1,500 nano-USD per output token. The fixture reports 12 input tokens and 3 output tokens, for a total of 7,500 nano-USD. The price version and source travel with the cost.

The loopback receiver exercises OTLP/HTTP JSON trace submission at `/v1/traces`, hexadecimal trace/span IDs, integer status codes, decimal nanosecond timestamps and typed attributes. It also returns a partial-success rejection. Protocol checked on November 27, 2026. [OTLP specification](https://opentelemetry.io/docs/specs/otlp/) · [OpenTelemetry trace schema](https://github.com/open-telemetry/opentelemetry-proto/blob/v1.7.0/opentelemetry/proto/trace/v1/trace.proto)
