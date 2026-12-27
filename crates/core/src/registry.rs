//! Every built-in tool, declared once.
//!
//! A tool used to live in four places that had to be kept in step by hand: the
//! JSON schema the model reads, the dispatcher that runs it, the diff the
//! approval card shows, and the permission layer's own `match` on its name.
//! Adding a tool meant editing all four and trusting that you had not missed
//! one. The registry is the one declaration, and the other three are read from
//! it: a name nobody wired up fails to compile, and a name nobody tests is
//! caught by a test here rather than by a user.
//!
//! What stays out of it, on purpose: MCP tools, whose names and schemas a
//! server chooses, and `spawn_agent`'s implementation, which lives in
//! `subagents.rs` next to the loop it runs.

use crate::permissions::Category;

/// One parameter of a tool, as data rather than as a line of JSON.
#[derive(Debug, Clone, Copy)]
pub struct Param {
    pub name: &'static str,
    pub kind: Kind,
    pub description: &'static str,
    /// The only values a model may send, when there are any.
    pub choices: &'static [&'static str],
    /// May be left out. Inside a list of objects this is what keeps a model
    /// from sending `replace_all: false` on every edit because the schema told
    /// it the field was required.
    pub optional: bool,
}

#[derive(Debug, Clone, Copy)]
pub enum Kind {
    Str,
    Int,
    Bool,
    /// A list of plain strings.
    Strings,
    /// A list whose every entry is an object with these properties.
    Objects(&'static [Param]),
}

const fn s(name: &'static str, description: &'static str) -> Param {
    Param { name, kind: Kind::Str, description, choices: &[], optional: false }
}

const fn int(name: &'static str, description: &'static str) -> Param {
    Param { name, kind: Kind::Int, description, choices: &[], optional: false }
}

const fn list(name: &'static str, description: &'static str, items: &'static [Param]) -> Param {
    Param { name, kind: Kind::Objects(items), description, choices: &[], optional: false }
}

/// A list of plain strings. Whether it is required is said where it is used:
/// the schema of a tool spells out its own top-level `required`, and inside a
/// list it is required unless marked optional.
const fn strings(name: &'static str, description: &'static str) -> Param {
    Param { name, kind: Kind::Strings, description, choices: &[], optional: false }
}

const fn opt_str(name: &'static str, description: &'static str) -> Param {
    Param { name, kind: Kind::Str, description, choices: &[], optional: true }
}

const fn opt_int(name: &'static str, description: &'static str) -> Param {
    Param { name, kind: Kind::Int, description, choices: &[], optional: true }
}

const fn opt_bool(name: &'static str, description: &'static str) -> Param {
    Param { name, kind: Kind::Bool, description, choices: &[], optional: true }
}

const fn one_of(name: &'static str, description: &'static str, choices: &'static [&'static str]) -> Param {
    Param { name, kind: Kind::Str, description, choices, optional: false }
}

/// The note that used to be copied into every single schema, 270 characters
/// each time, and once grew the whole system prompt by a third.
const HEADER: Param = s("header", "Short 1-line label in the user's language shown to the user.");

/// Which arguments name files on disk, so the permission layer can ask whether a
/// call reaches outside the project without knowing any tool names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Touches {
    /// `path`, plus `files[].path` when several are named at once.
    Files,
    /// The unified search: a path for list, a glob for files, or nothing for
    /// content. Only the argument that names a path is judged.
    Search,
    /// Nothing on disk, so the call cannot leave the project.
    Nothing,
}

/// What the approval card shows before the call runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preview {
    /// The unified edit tool: the mode decides whether this is a whole-file
    /// write, exact edits or a patch.
    File,
    /// Not a write: the card shows the call and no diff.
    None,
}

/// Which code runs the call. The tools crate matches on this, so a tool added
/// here without a handler anywhere is a compile error rather than a call that
/// answers `unknown tool`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handler {
    Read,
    Search,
    Edit,
    RunShell,
    Web,
    Skill,
    Task,
    UserInteraction,
    Plan,
    Memory,
    /// The chat this session serves: the headless mode's room. The tool only
    /// exists when the host wired an outbox (serve does, the TUI does not).
    ChatReply,
    /// Telegram actions through the bridge to the bot: reply, moderation,
    /// pins, reactions. The bot owns the token and re-checks every call.
    Telegram,
    /// GitHub issues of this project, one repository from the environment:
    /// search, read, create, comment.
    GitHub,
    Agent,
    /// The old two names are kept for the subagent internals, which still
    /// execute one verb each; the app offers `agent` instead.
    SpawnAgent,
    SendMessage,
}

impl Handler {
    /// The tool this handler belongs to. The registry test holds the two
    /// together, so a renamed tool cannot keep an old handler.
    pub fn tool_name(self) -> &'static str {
        match self {
            Handler::Read => "read",
            Handler::Search => "search",
            Handler::Edit => "edit",
            Handler::RunShell => "run_shell",
            Handler::Web => "web",
            Handler::Skill => "skill",
            Handler::Task => "task",
            Handler::UserInteraction => "user_interaction",
            Handler::Plan => "plan",
            Handler::Memory => "memory",
            Handler::ChatReply => "chat_reply",
            Handler::Telegram => "telegram",
            Handler::GitHub => "github",
            Handler::Agent => "agent",
            Handler::SpawnAgent => "spawn_agent",
            Handler::SendMessage => "send_message",
        }
    }
}

/// When the model is offered the tool. `Always` is the plain case; the rest are
/// offered only when what the server said, or Settings, says they can work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    /// Every conversation, whatever the window and whatever the model can do.
    Always,
    /// Only while web tools are on in Settings.
    Web,
/// Only the conversation at the top: a subagent does not review the work
    /// that sent it, and a tool it can never call is a tool it will ask for.
    Parent,
    /// Only when the host wired a chat outbox (`flashagent --serve` with the
    /// bot's room on the other side): the tool posts into that chat.
    Serve,
}

/// The tools in the order a request carries them. One order everywhere: a
/// warm-up, a retry or a turn that sends the same tools in another order sends
/// a different prefix, and the provider's prompt cache misses it. That is a
/// whole re-prefill paid for a sort nobody needed.
pub fn ordered_specs(specs: &mut [flashagent_llm::ToolSpec]) {
    specs.sort_by(|a, b| a.name.cmp(&b.name));
}

pub struct ToolDef {
    pub name: &'static str,
    pub description: &'static str,
    /// Everything this call takes, apart from the note in `HEADER`, which is
    /// added for every tool that does not say otherwise.
    pub params: &'static [Param],
    /// What must be there. The header is required for every tool that has one.
    pub required: &'static [&'static str],
    /// `false` for the two tools that are not narrated: asking a question, and
    /// writing down a plan the model already showed the user.
    pub has_header: bool,
    pub handler: Handler,
    pub category: Category,
    pub touches: Touches,
    pub preview: Preview,
    pub availability: Availability,
}

const PATH: Param = s("path", "File path");

/// `read` takes a list too, so up to 20 files are one call.
const FILES_ITEM: &[Param] = &[
    PATH,
    opt_int("offset", "1-based start line"),
    opt_int("limit", "Max lines"),
];

const FILES: Param = list(
    "files",
    "Batch up to 20 text files",
    FILES_ITEM,
);

const EDITS_ITEM: &[Param] = &[
    s("old_string", "Exact text to replace"),
    s("new_string", "Replacement"),
    opt_bool("replace_all", "All matches"),
];

const EDITS: Param = list("edits", "replace: ordered exact replacements", EDITS_ITEM);

const MEMORY_TYPE: Param = Param {
    name: "type",
    kind: Kind::Str,
    description: "Memory kind",
    choices: &["user", "feedback", "project", "reference"],
    optional: true,
};

const MEMORY_SCOPE: Param = Param {
    name: "scope",
    kind: Kind::Str,
    description: "Store scope (default global for user/feedback)",
    choices: &["project", "global", "all"],
    optional: true,
};

const MEMORY_PARAMS: &[Param] = &[
    one_of("command", "Memory command", &["view", "write", "delete"]),
    MEMORY_SCOPE,
    opt_str("path", "Topic name or MEMORY.md (omit on view to list)"),
    opt_str("file_text", "write: markdown body (creates or overwrites)"),
    opt_str("description", "write: 1-line index summary"),
    MEMORY_TYPE,
];

/// The modes of the unified file tools. A mode is a word the model has to say,
/// so a call cannot be half a read and half an edit.
const READ_MODE: Param = Param {
    name: "mode",
    kind: Kind::Str,
    description: "Read mode",
    choices: &["auto", "text", "outline", "image", "audio"],
    optional: true,
};

const SEARCH_MODE: Param = one_of(
    "mode",
    "Search mode",
    &["list", "files", "content"],
);

const EDIT_MODE: Param = one_of(
    "mode",
    "Edit mode",
    &["write", "replace"],
);

const SEARCH_PATH: Param = opt_str("path", "Subtree/dir (default root)");
const SEARCH_PATTERN: Param = opt_str("pattern", "Glob (files) or regex (content)");
const SEARCH_GLOB: Param = opt_str("glob", "content: file glob filter");
const SEARCH_CASE: Param = opt_bool("case_insensitive", "content: ignore case");
const SEARCH_LIMIT: Param = opt_int("limit", "Max lines (default 200, max 1000)");

const EDIT_CONTENT: Param = s("content", "write: full file text");

const WEB_ACTION: Param = one_of(
    "action",
    "Web action",
    &["search", "fetch"],
);
const WEB_QUERY: Param = opt_str("query", "search: query");
const WEB_COUNT: Param = opt_int("count", "search: result count (default 5)");
const WEB_URL: Param = opt_str("url", "fetch: http(s) URL");

const SKILL_ACTION: Param = one_of("action", "Skill action", &["list", "run"]);
const SKILL_NAME: Param = opt_str("name", "run: skill name");

const TASK_ACTION: Param = one_of("action", "Task action", &["list", "output", "stop"]);
const TASK_ID: Param = opt_int("task_id", "Background task id");

const GH_ACTION: Param = one_of(
    "action",
    "search — найти существующие issues; list — список issues по state/labels/limit без текстового запроса; get — прочитать один; create — завести новый; comment — дописать комментарий; close/reopen — закрыть или переоткрыть (обе требуют комментарий с причиной); edit — поправить заголовок или тело; commits — последние коммиты; file — прочитать файл репозитория; diff — дифф коммита.",
    &[
        "search", "list", "get", "create", "comment", "close", "reopen", "edit", "attach",
        "commits", "file", "diff",
    ],
);

const TG_ACTION: Param = one_of(
    "action",
    "reply — ответить на сообщение; delete — удалить сообщение; ban/unban — бан и разбан; mute/unmute — мут и размут; pin/unpin — закрепить и открепить; react — реакция; room_info — состав и статусы комнаты; resolve — ник в id; journal — журнал комнаты с фильтрами (minutes, last, user, query, threads), читай его перед вердиктом; avatar — скачать аватарку пользователя (user: id или @ник) в shots/ для read mode=image; video_zoom — вырезать 1–4 полноразмерных кадра ('00:04, 00:12.5') или 15 FPS раскадровку диапазона ('00:04-00:05.5', до 2 сек -> 1 сетка) из видео в shots/; spectrogram — построить спектрограмму аудиофайла (path, опционально msg_id для отправки в чат); shazam — распознать музыкальный трек из аудио- или видеофайла (path в shots/, опционально timestamps как стартовая секунда); forget_user — забыть данные юзера; publish — пост в канал; kb_search — поиск по базе знаний RX Playa (query, scope: all|releases|issues|docs|facts, limit); faq_list — список автоFAQ записей (опц. фильтр query); faq_set — создать или обновить автоFAQ (query — триггер >= 3 симв., text — ответ, только админ/дев); faq_del — удалить автоFAQ (query — ключ-триггер, только админ/дев); send_file — отправить файл/APK/документ в чат (path или GitHub url, опционально filename, text как подпись, msg_id, target).",
    &[
        "reply", "delete", "ban", "unban", "mute", "unmute", "pin", "unpin", "react", "room_info",
        "resolve", "journal", "avatar", "video_zoom", "spectrogram", "shazam", "forget_user", "publish",
        "kb_search", "faq_list", "faq_set", "faq_del", "send_file",
    ],
);
const PLAN_ACTION: Param = one_of(
    "action",
    "Plan action",
    &["create", "change", "done", "in_progress", "pending", "clear"],
);

const AGENT_ACTION: Param = one_of(
    "action",
    "Agent action",
    &["spawn", "message"],
);
const AGENT_TASK: Param = opt_str("task", "spawn: self-contained task");
const AGENT_STEPS: Param = opt_int("max_steps", "spawn: max steps (default/max 500)");
const AGENT_TIMEOUT: Param = opt_int("timeout_secs", "spawn: timeout seconds");
const AGENT_TO: Param = opt_str("to", "message: agent_id or \"parent\"");
const AGENT_MESSAGE: Param = opt_str("message", "message: note with file:line");

const INTERACTION_WHY: Param = opt_str("why", "Reason above card");

/// The built-in toolset, in the order the model reads it. `agent` is last
/// because it is the one that costs the most when called by mistake.
pub static TOOLS: &[ToolDef] = &[
    ToolDef {
        name: "read",
        description: "Read text (1-based line numbers), outline, image, or audio (default mode=auto). Pass files:[...] for up to 20 text files.",
        params: &[READ_MODE, PATH, opt_int("offset", "1-based start line"), opt_int("limit", "Max lines (default 2000)"), FILES],
        required: &[],
        has_header: false,
        handler: Handler::Read,
        category: Category::Read,
        touches: Touches::Files,
        preview: Preview::None,
        availability: Availability::Always,
    },
    ToolDef {
        name: "search",
        description: "Explore workspace: list dir, find files by glob, or grep content (path:line:text).",
        params: &[SEARCH_MODE, SEARCH_PATH, SEARCH_PATTERN, SEARCH_GLOB, SEARCH_CASE, SEARCH_LIMIT],
        required: &["mode"],
        has_header: false,
        handler: Handler::Search,
        category: Category::Read,
        touches: Touches::Search,
        preview: Preview::None,
        availability: Availability::Always,
    },
    ToolDef {
        name: "edit",
        description: "Edit a file: write (path+content) or replace (path+edits with exact old_string/new_string).",
        params: &[EDIT_MODE, PATH, EDIT_CONTENT, EDITS],
        required: &["mode", "path"],
        has_header: false,
        handler: Handler::Edit,
        category: Category::Write,
        touches: Touches::Files,
        preview: Preview::File,
        availability: Availability::Always,
    },
    ToolDef {
        name: "run_shell",
        description: "Run shell command in workspace. Set background:true for servers/watchers/long builds (returns task_id; manage via task). Tail-truncated.",
        params: &[
            s("command", "Shell command"),
            opt_bool("background", "Run detached (returns task_id)"),
            opt_int("timeout_ms", "Foreground timeout ms (default 120000, max 600000)"),
        ],
        required: &["command"],
        has_header: false,
        handler: Handler::RunShell,
        category: Category::Shell,
        touches: Touches::Nothing,
        preview: Preview::None,
        availability: Availability::Always,
    },
    ToolDef {
        name: "user_interaction",
        description: "Ask the user 1-10 structured questions with 2-6 options each.",
        params: &[
            INTERACTION_WHY,
            list(
                "questions",
                "Questions to ask",
                &[s("question", "Question"), strings("options", "2-6 options"), opt_bool("multi_select", "Allow multiple")],
            ),
        ],
        required: &["questions"],
        has_header: false,
        handler: Handler::UserInteraction,
        category: Category::Read,
        touches: Touches::Nothing,
        preview: Preview::None,
        availability: Availability::Always,
    },
    ToolDef {
        name: "memory",
        description: "Read/write/delete cross-session memory.",
        params: MEMORY_PARAMS,
        required: &["command"],
        has_header: false,
        handler: Handler::Memory,
        category: Category::Read,
        touches: Touches::Nothing,
        preview: Preview::None,
        availability: Availability::Always,
    },
    ToolDef {
        name: "plan",
        description: "Track multi-step plan: create/change (items), done/in_progress/pending (steps), clear.",
        params: &[
            PLAN_ACTION,
            list(
                "items",
                "create/change: step list",
                &[
                    s("text", "Step label"),
                    Param {
                        name: "status",
                        kind: Kind::Str,
                        description: "Step status",
                        choices: &["pending", "in_progress", "done"],
                        optional: true,
                    },
                ],
            ),
            strings(
                "steps",
                "done/in_progress/pending: 1-based index or text",
            ),
        ],
        required: &["action"],
        has_header: false,
        handler: Handler::Plan,
        category: Category::Read,
        touches: Touches::Nothing,
        preview: Preview::None,
        availability: Availability::Always,
    },
    ToolDef {
        name: "web",
        description: "Web search or page text fetch (untrusted data).",
        params: &[WEB_ACTION, WEB_QUERY, WEB_COUNT, WEB_URL],
        required: &["action"],
        has_header: false,
        handler: Handler::Web,
        category: Category::Net,
        touches: Touches::Nothing,
        preview: Preview::None,
        availability: Availability::Web,
    },
    ToolDef {
        name: "skill",
        description: "List available skills or read one by name.",
        params: &[SKILL_ACTION, SKILL_NAME],
        required: &["action"],
        has_header: false,
        handler: Handler::Skill,
        category: Category::Read,
        touches: Touches::Nothing,
        preview: Preview::None,
        availability: Availability::Always,
    },
    ToolDef {
        name: "task",
        description: "List, read output, or stop run_shell background tasks.",
        params: &[TASK_ACTION, TASK_ID],
        required: &["action"],
        has_header: false,
        handler: Handler::Task,
        category: Category::Read,
        touches: Touches::Nothing,
        preview: Preview::None,
        availability: Availability::Always,
    },
    ToolDef {
        name: "chat_reply",
        description: "Send a reply to ONE message of the chat this session is serving. Answer every member's message with its own call: message_id is the msg:N number the message carries (the journal uses the same ids). At most one reply per message: the first one is the answer, and a later call to the same message_id is ignored. Several members asked the same thing: send one reply and mention the rest with <a href=\"tg://user?id=...\">Name</a> links instead of repeating yourself. The text may use Telegram HTML (<b>, <a href>, <i>). No preamble, no recap of what you did in earlier turns, no reports about the state of the machine or the bot: the text is the answer itself. After answering the addressed messages, finish the turn. Do not use this tool when the task asked for a plain-text answer (an internal decision, a summary, a digest).",
        params: &[
            int("message_id", "The msg:N id of the message this reply answers"),
            s("text", "The reply text; Telegram HTML is allowed"),
        ],
        required: &["message_id", "text"],
        has_header: true,
        handler: Handler::ChatReply,
        category: Category::Read,
        touches: Touches::Nothing,
        preview: Preview::None,
        availability: Availability::Serve,
    },
    ToolDef {
        name: "telegram",
        description: "Действия в Telegram через бот-мост. reply — ответ (msg_id, text, HTML); delete — удалить (msg_id); ban/unban/mute/unmute берут user (id/@ник), срок мута решай сам (minutes); pin/unpin/react (emoji) берут msg_id (число после msg:, не id автора); чтобы отреагировать молча — вызови react и заверши ход пустым текстом или '[молчу]' без chat_reply. room_info — состав и статусы; resolve — @ник в id; publish — пост в канал. Чужая комната — target (если разрешено). В дев-комнате лимитов на ход нет (в users — до 8 мутаций, раз в 2с).",
        params: &[
            TG_ACTION,
            opt_str("target", "Чужая комната для действия: users или channel; без него действие идёт в свою комнату"),
            opt_int("msg_id", "Номер сообщения (msg:N) для reply/delete/pin/unpin/react — не id участника"),
            opt_str("text", "Текст для reply, publish или faq_set (ответ автоFAQ); Telegram HTML разрешён"),
            opt_str("user", "Кого касается ban/unban/mute/unmute/forget_user: числовой id или @ник"),
            opt_int("minutes", "Для mute: длительность мута в минутах (решение модели); для journal — окно в минутах назад"),
            opt_str("reason", "Причина бана для аудита; необязательно, но аудит всё запишет"),
            opt_str("emoji", "Реакция для react; по умолчанию ❤‍🔥 (сердце в огне) — переопределяй по случаю"),
            opt_str("query", "Для kb_search (поисковый запрос) или faq_list/faq_set/faq_del (ключ-триггер автоFAQ); для journal — подстрока в тексте сообщения"),
            opt_str("scope", "Для kb_search: область поиска — all, releases, issues, docs или facts"),
            opt_int("limit", "Для kb_search: сколько результатов вернуть (1–10, по умолчанию 5)"),
            opt_int("last", "Для journal: сколько последних сообщений взять (по умолчанию 40)"),
            opt_bool("threads", "Для journal: показать структуру тредов (кто на что отвечал)"),
            opt_str("path", "Для send_file/video_zoom/spectrogram/shazam: локальный путь к файлу внутри рабочей папки комнаты"),
            opt_str("url", "Для send_file: HTTPS-ссылка на файл с GitHub (релиз, raw, релизный APK и т.д.)"),
            opt_str("filename", "Для send_file: имя файла при отправке в Telegram (необязательно)"),
            opt_str("timestamps", "Для video_zoom: 1–4 таймкода ('00:04, 00:12.5') и/или 15 FPS диапазона ('00:04-00:05.5', до 2 сек -> 1 сетка)"),
        ],
        required: &["action"],
        has_header: true,
        handler: Handler::Telegram,
        // Разговор с комнатой не пишет файлов и не гоняет процессов: риск
        // ловят двойные гарды (тул и бот) и аудит, а не карточка одобрения.
        category: Category::Read,
        touches: Touches::Nothing,
        preview: Preview::None,
        // Always, not Serve: offering is decided by the wiring filter (no
        // bridge — no schema), and once offered the schema budget must
        // never drop the room's hands.
        availability: Availability::Always,
    },
    ToolDef {
        name: "github",
        description: "Issues и код репозитория проекта. search ищет существующие по строке — всегда ищи, прежде чем создавать: похожий баг уходит комментарием, а закрытый — reopen'ом с комментарием. list отдаёт список issues без текстового поиска (state: open|closed|all, labels, limit). get читает один issue (number). create заводит новый (title, body по-русски, labels, images — скрины прикрепляются к issue и видны на GitHub). comment пишет комментарий (number, body). close/reopen требуют comment (причина остаётся в issue). edit правит заголовок/тело (number, title?, body?). commits, file (path) и diff (sha) читают код. attach докидывает скрины к готовому issue. Репозиторий один, параметра нет.",
        params: &[
            GH_ACTION,
            opt_str("query", "Для search: слова, которые заведомо есть в похожем issue"),
            opt_str("state", "Для list: состояние issues — open (по умолчанию), closed или all"),
            opt_int("limit", "Для list: сколько issues вернуть (1–50, по умолчанию 20)"),
            opt_int("number", "Для get/comment/close/reopen/edit: номер issue"),
            opt_str("title", "Для create/edit: заголовок issue"),
            opt_str("body", "Для create/comment/edit/close/reopen: текст, по-русски"),
            opt_str("comment", "Для close/reopen: причина, она же комментарий в issue"),
            opt_str("labels", "Для create/list: метки через запятую (bug, enhancement)"),
            opt_str("path", "Для file: путь файла в репозитории"),
            opt_str("sha", "Для diff: хеш коммита (по умолчанию последний)"),
            strings("images", "Для create/attach: локальные пути картинок (shots/...) — будут загружены в ветку вложений и показаны в issue"),
        ],
        required: &["action"],
        has_header: true,
        handler: Handler::GitHub,
        // Запись в трекер чужого сервиса: риск ловит общий бюджет мутаций и
        // один репозиторий из окружения, а не карточка одобрения.
        category: Category::Read,
        touches: Touches::Nothing,
        preview: Preview::None,
        availability: Availability::Always,
    },
    ToolDef {
        name: "agent",
        description: "Subagents: spawn isolated general-purpose agent (returns agent_id) or message a running agent/parent.",
        params: &[AGENT_ACTION, AGENT_TASK, AGENT_STEPS, AGENT_TIMEOUT, AGENT_TO, AGENT_MESSAGE],
        required: &["action"],
        has_header: false,
        handler: Handler::Agent,
        category: Category::Read,
        touches: Touches::Nothing,
        preview: Preview::None,
        availability: Availability::Always,
    },
    ToolDef {
        name: "spawn_agent",
        description: "Spawn isolated subagent on self-contained task (returns agent_id).",
        params: &[
            opt_str("role", "Subagent role or profile (default general)"),
            s("task", "Self-contained task"),
            opt_int("max_steps", "Max steps (default/max 500)"),
            opt_int("timeout_secs", "Max wall-clock seconds"),
        ],
        required: &["task"],
        has_header: false,
        handler: Handler::SpawnAgent,
        category: Category::Read,
        touches: Touches::Nothing,
        preview: Preview::None,
        availability: Availability::Always,
    },
    ToolDef {
        name: "send_message",
        description: "Send non-blocking message to running agent (agent_id) or \"parent\".",
        params: &[
            s("to", "Target agent_id or \"parent\""),
            s("message", "Message with file:line citations"),
        ],
        required: &["to", "message"],
        has_header: false,
        handler: Handler::SendMessage,
        category: Category::Read,
        touches: Touches::Nothing,
        preview: Preview::None,
        availability: Availability::Always,
    },
];

/// The name a tool call answers through, whatever a prompt from before a
/// rename taught the model. The executor remaps it, and so does every check
/// that counts which tools the model has called: a renamed tool the model
/// still calls by its old name is not a tool it never called.
pub fn canonical_name(name: &str) -> &str {
    match name {
        "update_plan" => "plan",
        other => other,
    }
}

pub fn find(name: &str) -> Option<&'static ToolDef> {
    TOOLS.iter().find(|t| t.name == name)
}

/// Whether this tool is offered in a conversation with this window and these
/// settings. `core` is false for a window too small for the longer schemas: a
/// compact window gets the ten tools a short task needs and nothing else, so
/// the web tools wait with the rest of the extended set.
pub fn offered(def: &ToolDef, web: bool, parent: bool, serve: bool) -> bool {
    match def.availability {
        Availability::Always => true,
        Availability::Web => web,
        Availability::Parent => parent,
        Availability::Serve => serve,
    }
}

impl ToolDef {
    /// The JSON schema the model is sent, built from the parameters rather than
    /// pasted, so a property cannot be described in one place and typed in
    /// another.
    pub fn schema_json(&self) -> String {
        let mut props = String::from("{");
        if self.has_header {
            write_param(&mut props, &HEADER);
        }
        for param in self.params {
            write_param(&mut props, param);
        }
        props.push('}');

        let mut required: Vec<&str> = self.required.to_vec();
        if self.has_header {
            required.insert(0, "header");
        }
        let required = if required.is_empty() {
            String::new()
        } else {
            let names: Vec<String> = required.iter().map(|r| format!("\"{r}\"")).collect();
            format!(",\"required\":[{}]", names.join(","))
        };
        format!("{{\"type\":\"object\",\"properties\":{props}{required}}}")
    }
}

fn write_param(out: &mut String, param: &Param) {
    if !out.is_empty() && !out.ends_with('{') {
        out.push(',');
    }
    out.push_str(&format!("\"{}\":", param.name));
    out.push_str(&param_body(param));
}

fn param_body(param: &Param) -> String {
    let mut body = String::from("{\"type\":");
    body.push_str(match param.kind {
        Kind::Str => "\"string\"",
        Kind::Int => "\"integer\"",
        Kind::Bool => "\"boolean\"",
        Kind::Strings | Kind::Objects(_) => "\"array\"",
    });
    match param.kind {
        Kind::Strings => body.push_str(",\"items\":{\"type\":\"string\"}"),
        Kind::Objects(props) => {
            body.push_str(",\"items\":");
            body.push_str(&object_body(props));
        }
        Kind::Str | Kind::Int | Kind::Bool => {}
    }
    if !param.choices.is_empty() {
        let names: Vec<String> = param.choices.iter().map(|c| format!("\"{c}\"")).collect();
        body.push_str(&format!(",\"enum\":[{}]", names.join(",")));
    }
    if !param.description.is_empty() {
        body.push_str(&format!(",\"description\":{}", json_string(param.description)));
    }
    body.push('}');
    body
}

/// One entry of a list: an object with the properties it was declared with, and
/// only the ones that were not marked optional as required.
fn object_body(props: &[Param]) -> String {
    let mut inner = String::new();
    for prop in props {
        write_param(&mut inner, prop);
    }
    let names: Vec<String> =
        props.iter().filter(|p| !p.optional).map(|p| format!("\"{}\"", p.name)).collect();
    let required =
        if names.is_empty() { String::new() } else { format!(",\"required\":[{}]", names.join(",")) };
    format!("{{\"type\":\"object\",\"properties\":{{{inner}}}{required}}}")
}

fn json_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn send_message_takes_any_agent_id_and_not_only_the_parent() {
        // The description and the handler take any `agent_id`; an enum of one
        // value made a server with guided decoding send everything to the parent.
        let def = find("send_message").expect("send_message is registered");
        let to = def.params.iter().find(|p| p.name == "to").expect("the addressee is a parameter");
        assert!(to.choices.is_empty(), "the schema allows only {:?}", to.choices);
    }

    #[test]
    fn every_tool_has_one_name_and_one_handler() {
        let mut names = BTreeSet::new();
        for def in TOOLS {
            assert!(names.insert(def.name), "two tools are called {}: the second is never reached", def.name);
            assert_eq!(
                def.handler.tool_name(),
                def.name,
                "{} is declared with the handler for {}: a rename that leaves the old code behind",
                def.name,
                def.handler.tool_name()
            );
        }
        // And no handler without a tool: every variant is spoken for.
        let handled: BTreeSet<&str> = TOOLS.iter().map(|t| t.handler.tool_name()).collect();
        assert_eq!(handled.len(), TOOLS.len(), "two tools share a handler");
    }

    #[test]
    fn a_tool_that_says_it_takes_a_file_says_so_where_the_paths_are_named() {
        // The permission layer asks a tool which arguments are paths. Getting
        // this wrong is not a crash: it is a read or a write the user never
        // approved, outside their project.
        for def in TOOLS {
            if def.touches != Touches::Files {
                continue;
            }
            let names: BTreeSet<&str> = def.params.iter().map(|p| p.name).collect();
            assert!(names.contains("path"), "{} touches files but names no path argument", def.name);
        }
    }

    #[test]
    fn a_tool_that_shows_a_diff_is_a_tool_that_writes() {
        for def in TOOLS {
            match def.preview {
                Preview::None => {}
                _ => assert_eq!(
                    def.category,
                    Category::Write,
                    "{} shows a diff on an approval card but is not a write",
                    def.name
                ),
            }
        }
    }

    #[test]
    fn every_tool_tells_the_model_what_it_is_for_and_every_argument_what_it_is() {
        for def in TOOLS {
            assert!(!def.description.trim().is_empty(), "{} has no description", def.name);
            for param in all_params(def) {
                if param.name.is_empty() {
                    continue;
                }
                assert!(
                    !param.description.trim().is_empty(),
                    "{}::{} is in the schema with nothing said about it",
                    def.name,
                    param.name
                );
            }
        }
    }

    #[test]
    fn the_schema_is_valid_json_and_says_what_is_required() {
        for def in TOOLS {
            let schema = def.schema_json();
            let parsed: serde_json::Value = serde_json::from_str(&schema)
                .unwrap_or_else(|e| panic!("{} has a schema that is not JSON: {e}\n{schema}", def.name));
            assert_eq!(parsed["type"], "object", "{}", def.name);
            let props = parsed["properties"].as_object().expect("no properties");
            let required: Vec<&str> =
                parsed.get("required").and_then(|r| r.as_array()).map(|a| a.iter().filter_map(|v| v.as_str()).collect()).unwrap_or_default();
            for name in &required {
                assert!(props.contains_key(*name), "{} requires {name} but does not accept it", def.name);
            }
            // A tool that narrates its call cannot do it without the note.
            if def.has_header {
                assert!(required.contains(&"header"), "{} has a header it does not require", def.name);
            }
            for (name, _) in props {
                assert!(def.params.iter().any(|p| p.name == *name) || (def.has_header && name == "header"), "{}", def.name);
            }
        }
    }

    /// The description every tool's schema used to carry, twenty-three times.
    #[test]    fn the_narrating_note_is_written_once_and_reaches_every_tool_that_takes_it() {
        let narrated: Vec<&ToolDef> = TOOLS.iter().filter(|t| t.has_header).collect();
        assert_eq!(narrated.len(), 3, "only chat/tgbot tools retain required header: {}", narrated.len());
        for def in narrated {
            let schema: serde_json::Value = serde_json::from_str(&def.schema_json()).unwrap();
            assert_eq!(
                schema["properties"]["header"]["description"].as_str(),
                Some(HEADER.description),
                "{} describes its header differently",
                def.name
            );
        }
        // Coding tools omit header to save input & per-call output tokens.
        for def in TOOLS.iter().filter(|t| !t.has_header) {
            let schema: serde_json::Value = serde_json::from_str(&def.schema_json()).unwrap();
            assert!(schema["properties"].get("header").is_none(), "{} was given a header it does not use", def.name);
        }
    }

    /// The tool list is part of the prompt, read cold on every new session, so
    /// its size is a cost and not a detail. The schemas were once hand-written
    /// JSON with a 270-character note copied into each one; a guard is cheaper
    /// than rediscovering that in a cold start. Twenty-four tools measure about
    /// 13.1k characters, so the ceiling leaves room for a few more without
    /// What used to be a flat character cap is now the question the ladder
    /// answers: does the whole toolset still fit the tightest window we
    /// support, after the prompt has taken its share? A description can grow
    /// when it earns it and cannot grow quietly past that.
    #[test]
    fn the_whole_tool_list_stays_a_size_a_prompt_can_carry() {
        let total = crate::budget::tool_cost("gpt-4o", "", &TOOLS.iter().map(|d| d.schema_json()).collect::<Vec<_>>().join(""), "");
        let prompt = flashagent_llm::count_tokens("gpt-4o", crate::prompt::METHOD);
        let tightest = crate::budget::Budget::for_window(Some(64_000));
        let allowance = tightest.tool_allowance(prompt);
        assert!(
            total < allowance,
            "the schemas of {} tools come to {total} tokens, against {allowance} left on a 64k window \
             once a minimal prompt is in it",
            TOOLS.len()
        );
        // And a description that grows past a page is one that is saying two
        // things. Long is not the same as good: this is the guard on a runaway,
        // not a target.
        for def in TOOLS {
            assert!(def.description.len() < 1_200, "{} has a {} character description", def.name, def.description.len());
        }
    }

    /// A model must not be made to send a field it did not choose: inside a
    /// list of objects, only the properties a tool needs are required.
    #[test]
    fn a_list_entry_requires_only_what_it_needs() {
        let schema: serde_json::Value = serde_json::from_str(&find("edit").unwrap().schema_json()).unwrap();
        let item = &schema["properties"]["edits"]["items"];
        // A line-range edit names its lines instead of its text, so the model
        // must not be made to send an empty `old_string` just to satisfy the
        // schema; the tool itself refuses an edit that names neither.
        assert_eq!(item["required"], serde_json::json!(["old_string", "new_string"]));
        assert!(item["properties"]["old_string"].is_object(), "the field is still offered");
        assert!(item["properties"]["replace_all"].is_object(), "the field is still offered");
        // A plain list of strings stays a list of strings, not a list of
        // nameless objects.
        let ask: serde_json::Value = serde_json::from_str(&find("user_interaction").unwrap().schema_json()).unwrap();
        let questions = &ask["properties"]["questions"]["items"];
        assert_eq!(questions["type"], "object");
        assert_eq!(questions["required"], serde_json::json!(["question", "options"]));
        assert_eq!(questions["properties"]["options"]["items"]["type"], "string");
        assert!(ask["properties"]["options"].is_null(), "duplicate top-level options were removed");
    }

    #[test]
    fn a_tool_is_found_by_name_and_an_unknown_one_is_not() {
        assert_eq!(find("edit").unwrap().handler, Handler::Edit);
        assert!(find("write_files").is_none());
    }

    #[test]
    fn the_read_only_roles_can_only_be_given_tools_that_do_not_write() {
        // The role lists name tools by hand; a typo there would quietly give a
        // researcher a way to write, or nothing at all.
        for tool in crate::subagents::READ_ONLY_TOOLS {
            let def = find(tool).unwrap_or_else(|| panic!("the read-only roles name {tool}, which no tool is"));
            assert!(
                matches!(def.category, Category::Read | Category::Net),
                "a read-only role may use {tool}, which is a {:?}",
                def.category
            );
        }
    }

    /// A description pasted from another tool is a schema that promises the
    /// model a parameter nobody reads. `run_shell` carried `content`, copied
    /// whole from `write_file`, for a whole release: the handler has no such
    /// field, so a model that filled it in had it dropped in silence, and the
    /// only symptom was a wasted argument in a prompt that a size test guarded
    /// for length and never for meaning.
    #[test]
    fn a_description_never_travels_under_a_name_of_another_tool_s_parameter() {
        let mut seen: std::collections::BTreeMap<&str, (&str, &str)> = std::collections::BTreeMap::new();
        for def in TOOLS {
            let mut mine: std::collections::BTreeSet<(&str, &str)> = std::collections::BTreeSet::new();
            for param in all_params(def) {
                mine.insert((param.description, param.name));
            }
            for (description, name) in mine {
                let previous = seen.insert(description, (def.name, name));
                // The same argument described twice is a list form reusing its
                // parent's parameter, or a shared constant like PATH. Both are the
                // shape working as intended; only a description travelling under
                // a different name is a paste.
                if let Some((other_tool, other_name)) = previous {
                    assert_eq!(
                        other_name, name,
                        "{other_tool} and {} both describe a parameter as {description:?}, under the names {other_name:?} and {name:?}: one is advertising the other's argument",
                        def.name
                    );
                }
            }
        }
    }

    /// `run_shell` spent a release carrying `content`, pasted whole from
    /// `write_file`: the handler has no such field, so a model that filled it
    /// in had it dropped without a word. The check above cannot see that, being
    /// in the crate that declares the schemas rather than the one that reads
    /// them, so the argument list is pinned here instead.
    #[test]
    fn run_shell_offers_only_the_arguments_it_actually_reads() {
        let def = TOOLS.iter().find(|d| d.name == "run_shell").expect("run_shell is registered");
        let names: std::collections::BTreeSet<&str> = all_params(def).iter().map(|p| p.name).collect();
        let expected: std::collections::BTreeSet<&str> =
            ["command", "background", "timeout_ms"].into_iter().collect();
        assert_eq!(names, expected, "run_shell advertises an argument its handler never reads");
    }

    /// A tool whose description offers a list instead of the single form cannot
    /// require the parameters the list carries: following its own description is
    /// then a schema violation, which strict providers reject outright.
    #[test]
    fn a_tool_cannot_require_exactly_what_its_list_form_offers_instead() {
        for def in TOOLS {
            let mut in_list: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
            for param in def.params {
                if let Kind::Objects(props) = param.kind {
                    for p in props {
                        in_list.insert(p.name.to_string());
                    }
                }
            }
            if in_list.is_empty() {
                continue;
            }
            let all_required_are_in_the_list =
                !def.required.is_empty() && def.required.iter().all(|r| in_list.contains(*r));
            assert!(
                !all_required_are_in_the_list,
                "{} describes {} as an alternative to {:?}, and then requires exactly those, so following its own description breaks its own schema",
                def.name, def.params.iter().find(|p| matches!(p.kind, Kind::Objects(_))).map(|p| p.name).unwrap_or("?"), def.required
            );
        }
    }

    fn all_params(def: &ToolDef) -> Vec<&'static Param> {
        let mut out = Vec::new();
        collect(def.params, &mut out);
        out
    }

    fn collect(params: &'static [Param], out: &mut Vec<&'static Param>) {
        for param in params {
            out.push(param);
            match param.kind {
                Kind::Objects(props) => collect(props, out),
                Kind::Str | Kind::Int | Kind::Bool | Kind::Strings => {}
            }
        }
    }
}
