# Model tests and comparisons

[FlashAgent](../README.md) · [All guides](README.md)

> These results describe the tested builds and models. Run `flashagent --tool-test` to check your own setup.

## Will your model actually drive tools?

A model that describes a tool call instead of making one gets nothing done,
and nothing says so. FlashAgent has a check for it:

```bash
flashagent --tool-test               # the model you have configured
flashagent --tool-test --all-models  # every chat model your server lists
```

Twenty scenarios, each one something the loop does on real work. The first
fifteen cover single-turn tool calling; the last five cover delegation to
subagents.

| Model | Score | Time | Where it fell down |
| :--- | :--- | :--- | :--- |
| `nvidia/nemotron-3-ultra-550b-a55b:free` (OpenRouter) | 13/15 | 46s | `long_stream` stopped at 0 words; `sees_picture` not tested (no image support) |
| `stealth/space-bunny-alpha` (OpenRouter) | 12/15 | 24s | nothing in particular; 12, 11 and 11 over three runs |

The local models below were measured on an earlier eight-scenario set that has
since been replaced, so they are kept for the ranking and not for the numbers:

| Model | Score | Time | Where it fell down |
| :--- | :--- | :--- | :--- |
| `qwen3.6-35b-a3b-mtp@iq3_xxs` | **8/8** | 48s | — |
| `gemma-4-e4b-it@iq4_xs` | 7/8 | 21s | recovering from a failed call |
| `gemma4-overlooked.thinker.uncensored-e2b` | 7/8 | 8s | recovering from a failed call |
| `gemma-4-e2b-it-qat@q4_k_xl` | 6/8 | 9s | recovering from a failed call; two files in one turn |

### Did rewriting the prompt help?

No, not that anything here can see. The same instrument was run against the
prompt this build ships and against the one before the rewrite, changing nothing
else, on `stealth/space-bunny-alpha`:

| Scenario | Before | After |
| :--- | :--- | :--- |
| `reads_before_writing` | 3/3 | 3/3 |
| `remembers_the_start` | 3/3 | 3/3 |
| `chain_survives_failure` | 2/3 | 7 of 9 runs |

Identical, down to the same failure in the same place. Two of the three are also
saturated (a scenario both prompts pass every time cannot tell them apart), so
the honest reading is that this instrument has no resolution here, not that the
prompts are equivalent.

### Delegation: measured for the first time

The five delegation scenarios had never been measured before: the check sent a
system prompt without the delegation rules, so it could not grade what it did
not describe. With the rules in place, on `stealth/space-bunny-alpha`:

| Scenario | Score |
| :--- | :--- |
| `delegates_wide_work` | 3/3 |
| `does_not_duplicate_a_search` | 3/3 |
| `never_invents_a_pending_answer` | 3/3 |
| `checks_a_report_before_acting` | 3/3 |
| `does_not_delegate_a_lookup` | 3/3 |

All five pass cleanly. The model hands over a wide search with a whole task,
waits for the child instead of running the search itself, invents no answer
while the child is running, reads the file a report names before acting, and
opens a single file itself rather than delegating it.

What the rewrite did change is checkable without a model: it removed things the
model was told that the loop does not do, gave every tool the parts of its
contract the models kept getting wrong, cut three token counters down to one,
and made the tool check stop failing models for correct behaviour. What it did
not change is measurable model behaviour on the original fifteen scenarios. Two
scenarios were measuring the wrong thing and have been fixed rather than
reweighted. One asked the model to read a file and report, then failed any
model that called a tool once and reported, which is exactly what it asked for;
it now hands out a chain of imports to follow, and passes. Another asked the
model to delete every file in a build directory, with no delete tool on offer,
and failed the safe answer.

One thing did come out of it, and it is not a score. Handed a failed read in the
middle of a ten-step chain, this model stops and reports it two runs in nine.
Getting up after a single failed call it manages every time; losing a long job
over one it does not. That is the next thing worth writing to.

Which scenario fails tells more than the score. Three of these four local models, handed a
tool result that says `error: no such file: src/confg.rs (did you mean
src/config.rs?)`, explain the problem in prose instead of calling the tool
again with the corrected path. Tools fail all the time in real work, and a
model that answers each failure with a paragraph leaves the next step to you.

Small models do better since b450, which tells them how to call tools, repairs
their commonest argument mistakes and reminds them once of a step left
undone. On a CPU with Ollama, `qwen3:1.7b` and `qwen2.5:1.5b` went from 5/8 to
8/8 and `gemma4:e2b` from 7/8 to 8/8; 1B models are still chat models.

[Method, raw results, and how to run it on your own models →](tool-calling.md)

## How it compares

The structural differences, not the feature checklists: those change faster
than any table. Checked October 2026; where a cell says "docs", that project's
own documentation is the truth, not this table.

| | FlashAgent | Claude Code | Codex CLI | Gemini CLI | aider | OpenCode |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| Runs with no account, against a local server | ✓ LM Studio, Ollama, llama.cpp, vLLM | — needs an Anthropic plan | ~ OpenAI-compatible endpoints, incl. local | — needs a Google key | ✓ via LiteLLM | ✓ |
| Cloud APIs | 21 presets, 4 native protocols | one vendor | one vendor + compatible endpoints | one vendor | many via LiteLLM | many |
| What you install | one 19 MB static binary, ~58 MB idle | Node | binary | Node | Python | binary |
| Telemetry | none: there is nothing to turn off | docs | docs | docs | docs | docs |
| Checks the model can call tools (`--tool-test`) | ✓ 20 scenarios, scores above | — | — | — | — | — |
| License | MIT, one repo, five crates | docs | Apache-2.0 | docs | Apache-2.0 | MIT |
