# OpenAI Responses fixtures

These synthetic, credential-free examples exercise `POST /v1/responses` using `gpt-4.1` and the response snapshot `gpt-4.1-2025-04-14`. They model the documented protocol as consulted on November 27, 2026. No request was sent to a live model.

`request.json` includes chronological text, a one-pixel GIF, a previous function call and its result, strict function and output schemas, a hosted tool, and an output budget. Both invocation modes send the same request apart from the `stream` flag. [Create a response](https://developers.openai.com/api/reference/resources/responses/methods/create)

`ordered.json` and `ordered.sse` describe the same completed response. The SSE transcript contains selected events, including interleaved function argument deltas. An added function item associates `id` and `call_id`. Subsequent argument deltas reference `item_id` and `output_index`. `response.completed` supplies the ordered final output and usage. Additional output items exercise hosted search and a provider-specific reasoning item. [Streaming events](https://developers.openai.com/api/reference/resources/responses/streaming-events) · [Function calling](https://developers.openai.com/api/docs/guides/function-calling)

`disconnected.sse` ends after one valid function argument fragment. `refusal.json` exercises a refusal in an otherwise successful HTTP response. The test server also serves malformed, rate-limited and interrupted responses to check error handling.
