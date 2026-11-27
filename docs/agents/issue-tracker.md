# Local Markdown issue tracker

Give each feature a directory under `.scratch/<feature-slug>/`. Create it when publishing the first spec or ticket.

- Write the spec in `spec.md`.
- Write each implementation ticket in `issues/NN-<slug>.md`, numbering from `01`.
- Put `Status: <label>` near the top of each ticket. Use the values in `triage-labels.md`.
- Append discussion under `## Comments`.
- To fetch a ticket, open its path or look up its number within the feature directory.

## Wayfinder

Keep the effort’s Notes, Decisions-so-far, and Fog in `map.md`. Put each question in a numbered child ticket under `issues/`. Set `Type:` to `research`, `prototype`, `grilling`, or `task`.

List dependencies near the top as `Blocked by: 01, 02`. Pick the lowest-numbered open, unclaimed ticket whose dependencies are all resolved. Save `Status: claimed` before starting. When finished, append the answer under `## Answer`, set `Status: resolved`, and add a summary and ticket link to Decisions-so-far in `map.md`.
