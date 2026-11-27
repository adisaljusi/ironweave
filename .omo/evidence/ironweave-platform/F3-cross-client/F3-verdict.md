# F3 real-surface verification

**APPROVE.** Independent execution on product revision `61339a1` used a fresh Rust 1.100.0 build directory, a real API process and worker, Chromium 147.0.7727.15, and PostgreSQL 16. The later CI runner change touches no product code.

- [Scripted consumer](scripted.txt) returned A-104 in processing state.
- The SDK submitted run `1d1d2c87-6579-4b74-a3ef-2a00dd55e7d0`. Studio displayed the order, delivery policy and proposed change. At 390px the keyboard reached the approval control and reconnect restored the pending state. The CLI approved revision 5. The SDK, CLI and Studio agreed on completion at revision 10. [Terminal transcript](terminal.txt) · [Browser observations](studio.json) · [Pending screen](pending-narrow.png) · [Completed screen](completed.png)
- Independent receiver inspection found exactly one keyed mutation, order version 2 and one follow-up. The key contains the same run ID. [Ledger](ledger.json)
- Fresh failure probes passed for cancellation/unknown effects, stale-worker fencing and process-level takeover. Each designated test ran once. [SQLite recovery](sqlite-failure.txt) · [Stale worker](pg-fence.txt) · [Takeover](pg-takeover.txt)

All fixture client processes, the browser, the run-specific server/worker and the temporary schema were closed by the harness. This run used no live model credentials.
