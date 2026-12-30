# Connecting a model

[FlashAgent](../README.md) · [All guides](README.md)

Start your server, then run `flashagent` in your project directory. The first launch opens a setup wizard: pick a server from the list, or type any address as Custom. `flashagent --setup` runs it again, and whatever you pick there is saved as another provider beside the ones you have, or updates the one for that server.

## Providers

For a local FlashInference server listening on port 8036, choose **Custom** and enter `http://127.0.0.1:8036/v1`. For a remote server, use its configured address. Check the selected model with F3 and the reasoning options with F4.

| Provider | Address | Protocol | Key |
| :--- | :--- | :--- | :--- |
| **LM Studio** | `http://localhost:1234/v1` | OpenAI-compatible | none; loaded model, context size and reasoning presets are read from it |
| **Ollama** | `http://localhost:11434` | Ollama | none; `ollama pull qwen3-coder` first |
| **llama.cpp** | `http://localhost:8080/v1` | OpenAI-compatible | none; `llama-server -m model.gguf --jinja` |
| **vLLM** | `http://localhost:8000/v1` | OpenAI-compatible | none |
| **Jan** | `http://localhost:1337/v1` | OpenAI-compatible | none |
| **KoboldCpp** | `http://localhost:5001/v1` | OpenAI-compatible | none |
| **text-generation-webui** | `http://localhost:5000/v1` | OpenAI-compatible | none; start it with `--api` |
| **LocalAI** | `http://localhost:8080/v1` | OpenAI-compatible | none |
| **OpenCode Go** | `https://opencode.ai/inference/go/v1` | OpenAI-compatible | `OPENCODE_API_KEY`; [subscription](https://opencode.ai/go), key from the [console](https://opencode.ai/console); set-up steps above |
| **AgentRouter** | `https://agentrouter.org/v1` | OpenAI-compatible | `AGENTROUTER_API_KEY`; serves known coding agents and refuses the rest before the key: the preset presents itself as one they accept, the editor's User-Agent field changes it |
| **Anthropic** | `https://api.anthropic.com` | Anthropic | `ANTHROPIC_API_KEY` |
| **OpenAI** | `https://api.openai.com/v1` | OpenAI-compatible | `OPENAI_API_KEY` |
| **Gemini** | `https://generativelanguage.googleapis.com/v1beta` | Gemini | `GEMINI_API_KEY` or `GOOGLE_API_KEY` |
| **OpenRouter** | `https://openrouter.ai/api/v1` | OpenAI-compatible | `OPENROUTER_API_KEY` |
| **DeepSeek** | `https://api.deepseek.com/v1` | OpenAI-compatible | `DEEPSEEK_API_KEY` |
| **Mistral** | `https://api.mistral.ai/v1` | OpenAI-compatible | `MISTRAL_API_KEY` |
| **Groq** | `https://api.groq.com/openai/v1` | OpenAI-compatible | `GROQ_API_KEY` |
| **xAI** | `https://api.x.ai/v1` | OpenAI-compatible | `XAI_API_KEY` |
| **Together** | `https://api.together.xyz/v1` | OpenAI-compatible | `TOGETHER_API_KEY` |
| **Fireworks** | `https://api.fireworks.ai/inference/v1` | OpenAI-compatible | `FIREWORKS_API_KEY` |
| **Cerebras** | `https://api.cerebras.ai/v1` | OpenAI-compatible | `CEREBRAS_API_KEY` |
| **Custom** | any address | read from the address; <kbd>Tab</kbd> in the wizard changes it | optional |

## Bansos and other gateways that list only IDs

Choose **Custom**, **OpenAI-compatible** and `https://bansos.gratis/v1`.
Enter the key in the provider editor or use `FLASHAGENT_API_KEY`.
Select a model with **F3** and its reasoning effort with **F4**.

When Bansos returns only identifiers and basic ownership fields, FlashAgent
requests the [public OpenRouter model list](https://openrouter.ai/api/v1/models).
The catalog request uses a separate HTTP client, a fixed URL, no redirects
and no provider credentials, selected model names or conversation data.
OpenRouter can see the IP address and the FlashAgent user agent. The full
catalog is matched locally by exact ID or an unambiguous short ID. The model
name sent to Bansos stays unchanged. FlashAgent never sends chat requests to
OpenRouter as part of this lookup.

**OpenRouter** marks catalog information in the model and effort pickers.
**≈** marks an estimated context window. These are reference values for
context, tools, image input and reasoning levels. The gateway can impose
other limits or ignore fields. A configured context window takes precedence
over the estimate. Gateway entries that already include capability or limit
fields are left alone. Catalog matching never enables FlashInference Persistent,
imports another provider's sampling restrictions or sets a reply limit.

The catalog is held in memory for 15 minutes. A failed fetch leaves the
gateway list usable and delays the next lookup for 30 seconds. There is no
bundled table of models. Set `FLASHAGENT_CATALOG_HOSTS=` to disable lookups.
To allow another HTTPS gateway, replace the default list with exact hostnames,
for example `FLASHAGENT_CATALOG_HOSTS=bansos.gratis,gateway.example`.
Local endpoints are excluded.

## Qwen4 and Swift

Model IDs containing `qwen4` use the bundled [Qwen4 vocabulary](../crates/llm/src/tokenizer/README.md) for local token counts, including streamed text. Server usage takes precedence when it arrives. Run `flashagent --licenses` for the application and vocabulary licenses.

In terminal chat, `Qwen4 Thinking Adapted FFI` and model IDs containing `Swift-Qwen4` get additional guidance for investigating a problem, testing a fix and explaining progress. The model can send a short update in the same response as a tool call. Open **Work** to revisit the updates after the answer. Ask for silent work or an exact response format to skip updates. The model decides what to write.

This guidance leaves the reasoning level, sampling settings and server configuration alone. It only applies in the interactive chat, including Persistent tasks. Scripts using `-p`, Telegram, the dual-model orchestrator and autonomous runs keep their usual prompts.

## OpenCode Go

No server on the machine at all? **OpenCode Go** is a $10/month subscription ([opencode.ai/go](https://opencode.ai/go)) for a curated set of coding models: Kimi, GLM, DeepSeek, MiniMax, Claude Haiku and more, all behind one API key.

1. Subscribe at [opencode.ai/go](https://opencode.ai/go) and copy an API key from the [console](https://opencode.ai/console).
2. Run `flashagent`, pick **OpenCode Go** in the wizard, paste the key (or `export OPENCODE_API_KEY=...` first; the wizard notices it).
3. Pick a model; `kimi-k3.1-pro`, `glm-5.3-flash` and `deepseek-v4.1-flash` are the plan's strong coders.

FlashAgent follows the Go API's rules for outside agents: it names itself `flashagent/<version>` and marks every request with an `x-opencode-session` header: one id per conversation, kept when a session is resumed, which is what their routing and prompt caching key on. The same key also serves pay-as-you-go console credit at `https://opencode.ai/inference/v1`; add that address as Custom for the full console model list.

## Managing connections

**Providers.** Each saved provider has a name, a protocol, an address, a key (optional) and the model to start with there. `/provider` lists them, the one in use marked, and switches to another without a restart: FlashAgent asks the new server what it runs, takes up the model you last used there (or the one it has loaded), and the conversation carries on where it was. `/provider <name>` switches straight to one. The same menu adds a provider (the wizard's steps, without the rest of the setup) and edits them: name, protocol, address, key and model, or deletes one. <kbd>Tab</kbd> → General → Provider does the same from Settings. A switch waits until the model has finished answering. Changing the model with <kbd>F3</kbd> saves it for the provider in use.

**User-Agent.** Some gateways (AgentRouter among them) serve only the coding agents they know and refuse every other client before even reading the key. The AgentRouter preset already presents itself as a client they accept; for anything typed by hand, `FLASHAGENT_USER_AGENT` names the agent for every provider, and a provider's own **User-Agent** field (in the provider editor) names it for that one alone.

**Responses API.** An OpenAI-compatible provider stays on Chat Completions unless the server explicitly refuses that endpoint and asks for `/responses`. FlashAgent then switches that model to Responses for the rest of the session, including tool calls, image input, reasoning replay and usage. A switch of model or provider resets the learned choice; a Custom address ending in `/v1/responses` selects Responses immediately. Requests use `store: false` and carry the conversation locally. If an initial HTTP 400 says a replay item belongs to another Azure resource, FlashAgent retries once without the opaque items, keeping visible reasoning, messages and tool calls/results. The accepted mode is remembered only for that model/provider; an accepted stream is never resubmitted.

AgentRouter currently omits context and effort metadata from `/models`. For the exact `gpt-6.1-sol`, `gpt-5.6-sol` and `gpt-6-astra` ids, FlashAgent supplies reference limits and effort levels checked against the [public OpenCode model catalog](https://opencode.ai/inference/v1/models). Any limits or effort levels the connected server reports override these defaults; aliases remain unknown.

**Keys.** A key typed in the wizard or the provider editor is saved with that provider in the config file and shown masked. A provider without a saved key uses its usual environment variable (the Key column), then `FLASHAGENT_API_KEY`; the wizard says when it has found one.

In `config.json` the providers look like this; `protocol` is `openai`, `anthropic`, `gemini` or `ollama`, and an empty `model` means the one the server has loaded, else its first. A config from an older build, with `backend_url`, `api_key` and `model`, is read as one provider.

```json
{
  "providers": [
    { "name": "LM Studio", "protocol": "openai", "url": "http://localhost:1234/v1", "model": "qwen3-coder-30b" },
    { "name": "Anthropic", "protocol": "anthropic", "url": "https://api.anthropic.com", "model": "" }
  ],
  "active_provider": "LM Studio"
}
```

```bash
flashagent --url http://localhost:11434 --model qwen3-coder
```

`--url` talks to that server for this run only and saves nothing about it; a saved provider at the same address lends its key and model. `--model` switches the model and saves it for the provider in use as the one to start with next time.

## Configuration

Settings live in `~/.flashagent/config.json` (`%USERPROFILE%\.flashagent\config.json` on Windows); change them in the app with <kbd>Tab</kbd> on an empty prompt or `/settings`. `flashagent --help` lists every flag; `-y` / `--yes` skips the question whether you trust the folder. The app also reads:

| Variable | Effect |
| :--- | :--- |
| `ANTHROPIC_API_KEY`, `OPENCODE_API_KEY`, `OPENAI_API_KEY`, `GEMINI_API_KEY`, `GOOGLE_API_KEY`, `OPENROUTER_API_KEY`, ... | Key for the provider they belong to (see [Connecting a model](#connecting-a-model)), used when it has none saved |
| `FLASHAGENT_API_KEY` | Key for any provider that has none saved and none in its own variable |
| `FLASHAGENT_CONFIG_PATH` | Use this config file instead of `~/.flashagent/config.json` |
| `FLASHAGENT_TRUST_DIR` | Set to anything: skip the folder trust question, like `--yes` |
| `BRAVE_API_KEY` | Try Brave Search first in the default [web search](#web-search) order |
| `FLASHAGENT_SEARCH_PROVIDERS` | Restrict search to an ordered, comma-separated list of services |
| `VISUAL`, `EDITOR` | Editor for <kbd>Ctrl</kbd>+<kbd>E</kbd> when Settings names none (otherwise `nano`) |
| `FLASHAGENT_TOOL_TEST_JSON` | `--tool-test` also writes its raw results to this file |
| `FLASHAGENT_DEV` | `1` turns self-updates off |
| `COLORFGBG` | Set by many terminals; a white background there picks the light color theme |

On Windows, `run_shell` uses Git Bash when Git for Windows is installed and `cmd.exe` otherwise; the model is told which, so it writes commands for that shell.

## Web search

The built-in `web` tool asks for five links by default. Its `count` ranges from 1 to 20. Results include a title, a URL and a short excerpt when available. FlashAgent removes duplicate links and fits complete entries into the tool output limit. A page is fetched only when requested separately.

Click a search row once to see all retained results. Long URLs wrap across lines. The copy action keeps the original text. A zero count means the service answered and found no matches. A failed search shows a short reason instead. Expand it to read the diagnostic.

Without a key, FlashAgent tries [Firecrawl](https://docs.firecrawl.dev/rate-limits) → [Mwmbl](https://developer.mwmbl.org/) → DuckDuckGo. With `BRAVE_API_KEY`, [Brave Search](https://api-dashboard.search.brave.com/documentation/services/web-search) comes first. Only Brave receives that key. The next service receives the same query only if the previous service is unavailable, rejects it, times out, returns a bot check or sends an unreadable reply. A valid answer ends the search, even when it has zero matches.

To choose which services may see a query, set `FLASHAGENT_SEARCH_PROVIDERS` before starting FlashAgent. Each line below is a separate launch.

```sh
FLASHAGENT_SEARCH_PROVIDERS=firecrawl,mwmbl flashagent
FLASHAGENT_SEARCH_PROVIDERS=duckduckgo flashagent
FLASHAGENT_SEARCH_PROVIDERS=brave flashagent
```

The last command needs `BRAVE_API_KEY`. Brave is skipped when its key is missing. An empty list, an unknown service or a list with no usable service stops search before a query is sent. This setting controls search only. To disable both search and page retrieval, switch off **Web tools** in Settings or disable `web` in `/tools`.

FlashAgent allows up to 24 seconds for a lookup. It pauses a provider after a bot check (normally 10 minutes) or HTTP 429 (normally 5 minutes) and honors a valid `Retry-After` delay. Public services have their own quotas. If every service is unavailable, the tool reports the problem so the model can use a known URL or wait.

Identical searches within a conversation share a request. Up to 32 queries are cached in memory. Results can be reused for two minutes and empty answers for 20 seconds. The terminal drops this cache on `/clear`, session switch or disabling web access. Each `--serve` conversation has a separate cache. Public endpoint rate limits apply across the process. Saved conversations can still contain tool calls and results.

When a service blocks a request or search is disabled, the agent does not automatically prompt the model to retry the failed call. The model still receives the diagnostic and can choose another source. FlashAgent can still ask the model to fix a malformed call, such as a search missing its query.
