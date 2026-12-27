/// `(Some(thinking), answer)`, or `(None, original)` when there is none.
pub fn extract_thinking_from_text(text: &str) -> (Option<String>, String) {
    let t = text.trim_start();
    if let Some(rest) = t.strip_prefix("<think>") {
        if let Some(end) = rest.find("</think>") {
            let think = rest[..end].trim().to_string();
            let after = rest[end + "</think>".len()..].trim_start().to_string();
            return (Some(think), after);
        } else {
            let think = rest.trim().to_string();
            return (Some(think), String::new());
        }
    }

    if t.starts_with("Thinking Process:")
        || t.starts_with("Thinking:\n")
        || t.starts_with("[Stage:")
        || t.starts_with("### Stage:")
    {
        let mut thinking_lines = Vec::new();
        let mut answer_lines = Vec::new();
        let mut in_thinking = true;

        for line in text.lines() {
            let trimmed = line.trim();
            if in_thinking {
                if trimmed.is_empty()
                    || trimmed.starts_with("Thinking Process:")
                    || trimmed.starts_with("Thinking:")
                    || is_step_line(trimmed)
                {
                    thinking_lines.push(line);
                } else {
                    in_thinking = false;
                    answer_lines.push(line);
                }
            } else {
                answer_lines.push(line);
            }
        }

        let think_str = thinking_lines.join("\n").trim().to_string();
        let ans_str = answer_lines.join("\n").trim().to_string();
        if !think_str.is_empty() {
            return (Some(think_str), ans_str);
        }
    }

    // A model without a reasoning channel may narrate thinking as this project's
    // prompt asks (REASONING INSTRUCTIONS in prompt.rs): paragraphs opening with a
    // bold stage title. Thinking runs through every such paragraph and stops at
    // the first that is not one. Requiring the known vocabulary and at least two
    // in a row keeps an answer's own `**Summary**` heading from being swallowed.
    let blocks: Vec<&str> = text.split("\n\n").map(str::trim).filter(|b| !b.is_empty()).collect();
    let mut split_at = 0;
    for block in &blocks {
        let first_line = block.lines().next().unwrap_or("").trim();
        if looks_like_a_stage_title(first_line) {
            split_at += 1;
        } else {
            break;
        }
    }
    if split_at >= 2 {
        let think_str = blocks[..split_at].join("\n\n").trim().to_string();
        let ans_str = blocks[split_at..].join("\n\n").trim().to_string();
        if !think_str.is_empty() {
            return (Some(think_str), ans_str);
        }
    }

    (None, text.to_string())
}

/// From the stage titles the prompt asks for. A line needs both a step shape
/// and one of these words, so a real answer's heading does not qualify.
const STAGE_KEYWORDS: &[&str] = &[
    "understanding", "analyz", "evaluat", "inspecting", "planning", "formulating", "synthesizing",
    "deepening", "refining", "verifying",
];

fn looks_like_a_stage_title(line: &str) -> bool {
    is_step_line(line) && {
        let lower = line.to_lowercase();
        STAGE_KEYWORDS.iter().any(|k| lower.contains(k))
    }
}

pub(crate) fn is_step_line(line: &str) -> bool {
    let t = line.trim();
    if t.starts_with("[Stage:") || t.starts_with("[stage:") || t.starts_with("[Phase:") || t.starts_with("[Step:") {
        return t.contains(']');
    }
    if t.starts_with("### ") || t.starts_with("## ") {
        return true;
    }
    if t.starts_with("**") && t.ends_with("**") && t.len() > 4 {
        return true;
    }
    if let Some(body) = t.strip_prefix("* ").or_else(|| t.strip_prefix("- ")) {
        body.contains(':')
    } else {
        t.split_once(". ").is_some_and(|(n, rest)| {
            !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) && rest.contains(':')
        })
    }
}
