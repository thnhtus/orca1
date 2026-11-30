# Taste
- Writes requests in Vietnamese (terse, imperative phrasing) and expects replies in Vietnamese. Confidence: 0.8
- Asks for progress recaps inline in the chat ("recap ở đây đi") before continuing to the next phase — wants to re-orient on current state in-conversation, not only in the docs. Confidence: 0.5
- Prefers a full written plan/strategy before code changes on large tasks; asks for the end-to-end plan ("lên plan cho toàn bộ ... migration") rather than jumping straight into scaffolding. Confidence: 0.65
- For large multi-phase projects, prefers the plan decomposed into separate files for each phase/work item rather than kept as one document. Confidence: 0.9
- Delegates whole workstreams to spawned workflow subagents and expects long autonomous runs; continuation nudges are minimal ("tiếp tục") rather than re-stated requirements, so keep momentum and only stop for real blockers. Confidence: 0.5
- Favors decisive removal over staged coexistence: when migrating off an old stack, wants the old runtime gone entirely rather than kept as a fallback or compatibility shim ("bỏ hẳn electron đi" → no parallel Electron, no long-lived preload compat layer). Confidence: 0.6
