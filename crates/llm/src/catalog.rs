//! Online hints for OpenAI gateways that return only model identifiers.
//! Matching is local. Never pass a provider client, request headers, or a
//! particular model name to the public catalog.
use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde_json::Value;
use tokio::sync::Mutex;

use crate::{DiscoveredModel, ThinkingProfile, ThinkingProtocol};

const URL: &str = "https://openrouter.ai/api/v1/models";
const MAX_BYTES: usize = 8 * 1024 * 1024;

fn enabled(url: &str, hosts: Option<&str>) -> bool {
    let Some(url) = crate::protocol::parse_url(url) else {
        return false;
    };
    let Some(host) = url.host_str() else { return false };
    url.scheme() == "https"
        && !crate::protocol::is_local_url(url.as_str())
        && hosts
            .unwrap_or("bansos.gratis")
            .split(',')
            .any(|allowed| host.eq_ignore_ascii_case(allowed.trim()))
}

// Treat even an explicit false or an empty capability list as authoritative.
// Extra provider-specific fields can carry policy we do not understand.
fn bare(row: &Value) -> Option<&str> {
    let fields = row.as_object()?;
    fields
        .keys()
        .all(|k| {
            matches!(
                k.as_str(),
                "id" | "object"
                    | "created"
                    | "created_at"
                    | "owned_by"
                    | "display_name"
                    | "name"
                    | "type"
                    | "permission"
                    | "root"
                    | "parent"
            )
        })
        .then(|| row["id"].as_str())?
}

#[derive(Clone)]
struct Hint {
    context: usize,
    tools: bool,
    vision: bool,
    efforts: Vec<String>,
}

type Index = HashMap<String, Option<Hint>>;

fn index(list: &Value) -> Option<Index> {
    let mut map = Index::new();
    for row in list["data"].as_array()? {
        let Some(id) = row["id"].as_str().filter(|s| !s.is_empty()) else {
            continue;
        };
        // A bare slug is usable only when exactly one publisher lists it.
        let hint = row["context_length"]
            .as_u64()
            .filter(|n| (1..=100_000_000).contains(n))
            .map(|n| {
                let tools = row["supported_parameters"]
                    .as_array()
                    .is_some_and(|p| p.iter().any(|v| v == "tools"));
                let vision = row["architecture"]["input_modalities"]
                    .as_array()
                    .is_some_and(|p| p.iter().any(|v| v == "image"));
                let levels = row["reasoning"]["supported_efforts"].as_array();
                let efforts = ["none", "minimal", "low", "medium", "high", "xhigh", "max"]
                    .into_iter()
                    .filter(|level| levels.is_some_and(|a| a.iter().any(|v| v == level)))
                    .map(str::to_owned)
                    .collect();
                Hint {
                    context: n as usize,
                    tools,
                    vision,
                    efforts,
                }
            });
        let mut add = |key: &str| {
            map.entry(key.to_owned())
                .and_modify(|entry| *entry = None)
                .or_insert_with(|| hint.clone());
        };
        add(id);
        if let Some((_, slug)) = id.split_once('/') {
            if !slug.contains('/') && !slug.is_empty() {
                add(slug);
            }
        }
    }
    (!map.is_empty()).then_some(map)
}

async fn fetch() -> Option<Index> {
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("FlashAgent")
        .timeout(Duration::from_secs(5))
        .build()
        .ok()?;
    let mut response = client.get(URL).send().await.ok()?;
    if !response.status().is_success() || response.content_length().is_some_and(|n| n > MAX_BYTES as u64) {
        return None;
    }
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if chunk.len() > MAX_BYTES - data.len() {
            return None;
        }
        data.extend_from_slice(&chunk);
    }
    index(&serde_json::from_slice(&data).ok()?)
}

fn apply(models: &mut [DiscoveredModel], ids: &std::collections::HashSet<&str>, map: &Index) {
    for model in models {
        if !ids.contains(model.id.as_str())
            || model.prompt_budget().is_some()
            || !model.thinking.is_unreported()
            || model.supports_tools
            || model.supports_vision
            || model.persistent.is_some()
            || model.tool_progress
        {
            continue;
        }
        let Some(Some(hint)) = map.get(&model.id) else { continue };
        model.context_length = Some(hint.context);
        model.limits.openrouter_estimate = true;
        model.supports_tools = hint.tools;
        model.supports_vision = hint.vision;
        if !hint.efforts.is_empty() {
            // The target is Chat Completions. OpenRouter's own request shape,
            // sampling policy, defaults and provider-specific caps do not apply.
            model.thinking = ThinkingProfile {
                protocol: ThinkingProtocol::ReasoningEffort,
                presets: hint.efforts.clone(),
                default_preset: None,
                supported: true,
            };
        }
    }
}

pub(crate) async fn enrich(url: &str, listing: &Value, models: &mut [DiscoveredModel]) {
    if !enabled(url, std::env::var("FLASHAGENT_CATALOG_HOSTS").ok().as_deref()) {
        return;
    }
    let Some(rows) = listing.get("data").unwrap_or(listing).as_array() else {
        return;
    };
    let ids = rows.iter().filter_map(bare).collect::<std::collections::HashSet<_>>();
    if ids.is_empty() {
        return;
    }
    // One refresh per process even when the wizard and chat discover concurrently.
    // A short negative cache avoids retrying every time the picker is opened.
    static CACHE: Mutex<Option<(Instant, Option<Index>)>> = Mutex::const_new(None);
    let mut cache = CACHE.lock().await;
    if cache.as_ref().is_none_or(|(until, _)| Instant::now() >= *until) {
        let result = fetch().await;
        let ttl = if result.is_some() { 900 } else { 30 };
        *cache = Some((Instant::now() + Duration::from_secs(ttl), result));
    }
    if let Some((_, Some(map))) = cache.as_ref() {
        apply(models, &ids, map);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::thinking::{parse_server_models, ServerKind};
    use crate::{ApiProtocol, Client, Endpoint};
    use serde_json::json;

    fn fixture(id: &str) -> Value {
        json!({"id":id, "context_length":1050000, "supported_parameters":["tools","reasoning"],
            "architecture":{"input_modalities":["image","text"]},
            "top_provider":{"max_completion_tokens":128000},
            "reasoning":{"supported_efforts":["max","xhigh","high","medium","low"],"default_effort":"high","persistent":true}})
    }

    fn resolve(list: Value, catalog: Value) -> Vec<DiscoveredModel> {
        let mut models = parse_server_models(&list);
        let ids = list["data"].as_array().unwrap().iter().filter_map(bare).collect();
        apply(&mut models, &ids, &index(&catalog).unwrap());
        models
    }

    #[test]
    fn only_exact_opted_in_https_hosts_are_eligible() {
        let base = "https://bansos.gratis/v1/models";
        assert!(enabled(base, None));
        assert!(!enabled(base, Some("")));
        assert!(!enabled("https://example.org/bansos.gratis/v1/models", None));
        assert!(!enabled("https://bansos.gratis.example.org/v1/models", None));
        assert!(!enabled("http://bansos.gratis/v1/models", None));
        assert!(!enabled("https://127.0.0.1/v1/models", Some("127.0.0.1")));
        assert!(enabled(
            "https://second.example/v1/models",
            Some("first.example, SECOND.example")
        ));
    }

    #[test]
    fn bare_gateway_keeps_its_ids_and_uses_chat_completions_fields() {
        let list = json!({"object":"list","success":true,"data":[
            {"id":"model-x","object":"model","created":1626777600,"owned_by":"openai"},
            {"id":"model-x-mini"}, {"id":"unknown/model-x"}
        ]});
        let models = resolve(
            list,
            json!({"data":[fixture("vendor/model-x"),fixture("vendor/other")]}),
        );
        assert_eq!(models.len(), 3);
        let m = &models[0];
        assert_eq!(m.id, "model-x");
        assert!(m.limits.openrouter_estimate && m.supports_tools && m.supports_vision);
        assert!(m.capabilities_summary().contains("OpenRouter · ~"));
        assert_eq!(m.prompt_budget(), Some(1_050_000));
        assert_eq!(m.limits.output, None);
        assert!(m.persistent.is_none() && !m.tool_progress);
        assert_eq!(m.thinking.presets, ["low", "medium", "high", "xhigh", "max"]);
        assert_eq!(m.thinking.default_preset, None);
        let mut body = json!({});
        m.thinking.apply_to_request(&mut body, "xhigh");
        assert_eq!(body, json!({"reasoning_effort":"xhigh"}));
        assert!(models[1..].iter().all(|m| !m.limits.openrouter_estimate));
    }

    #[test]
    fn gateways_own_their_metadata_and_ambiguous_slugs_are_skipped() {
        let list = json!({"data":[{"id":"x"},{"id":"vendor/x"},{"id":"y","capabilities":{"vision":false}},
            {"id":"z","supported_parameters":[]},{"id":"w","context_length":8192},{"id":"s","state":"loaded"}]});
        let models = resolve(
            list,
            json!({"data":[fixture("vendor/x"),fixture("other/x"),fixture("v/y"),
            fixture("v/z"),fixture("v/w"),fixture("v/s")]}),
        );
        assert_eq!(
            models
                .iter()
                .filter(|m| m.limits.openrouter_estimate)
                .map(|m| m.id.as_str())
                .collect::<Vec<_>>(),
            ["vendor/x"]
        );
        assert!(!models[2].supports_vision);
        assert_eq!(models[4].prompt_budget(), Some(8192));
    }

    #[test]
    fn malformed_or_missing_metadata_never_invents_a_ladder() {
        assert!(index(&json!({"error":"busy"})).is_none());
        let models = resolve(
            json!({"data":[{"id":"a"},{"id":"b"},{"id":"c"}]}),
            json!({"data":[
            {"id":"a","context_length":0}, {"id":"b","context_length":4096,"supported_parameters":["reasoning"]},
            {"id":"c","context_length":-1}]}),
        );
        assert!(models.iter().all(|m| m.thinking.is_unreported()));
        assert_eq!(models[0].prompt_budget(), None);
        assert_eq!(models[1].prompt_budget(), Some(4096));
        assert_eq!(models[2].prompt_budget(), None);
    }

    #[test]
    fn explicit_window_and_learned_levels_win_over_catalog_hints() {
        let client = Client::new(
            Endpoint::new(ApiProtocol::OpenAi, "https://gateway.example/v1", None).with_context_window(Some(32000)),
            "m",
        );
        let models = resolve(json!({"data":[{"id":"m"}]}), json!({"data":[fixture("vendor/m")]}));
        let settle = || {
            client
                .settle_discovery(0, models.clone(), ServerKind::Other, None)
                .unwrap()
        };
        let active = settle().active_model.unwrap();
        assert_eq!(active.context_display().as_deref(), Some("32k ctx"));
        assert_eq!(active.prompt_budget(), Some(32000));
        let mut taught = active.thinking;
        taught.presets = vec!["low".into(), "high".into()];
        client.set_profile(taught.clone());
        for _ in 0..2 {
            assert_eq!(settle().active_model.unwrap().thinking, taught);
            assert_eq!(client.profile().unwrap(), taught);
        }
    }
}
