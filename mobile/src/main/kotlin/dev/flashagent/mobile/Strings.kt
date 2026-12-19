package dev.flashagent.mobile

import android.content.Context
import androidx.compose.runtime.Composable
import androidx.compose.runtime.compositionLocalOf
import java.util.Locale

internal val LocalEnglish = compositionLocalOf { false }

internal fun resolveEnglish(mode: String): Boolean =
    when (mode.trim().lowercase()) {
        "en" -> true
        "ru" -> false
        else -> !Locale.getDefault().language.startsWith("ru", ignoreCase = true)
    }

internal fun resolveEnglish(context: Context): Boolean {
    val mode =
        runCatching {
            context
                .getSharedPreferences("appearance", Context.MODE_PRIVATE)
                .getString("languageMode", "auto")
        }.getOrNull() ?: "auto"
    return resolveEnglish(mode)
}

@Composable
internal fun tr(ru: String, en: String): String = if (LocalEnglish.current) en else ru

internal fun tr(en: Boolean, ru: String, enText: String): String = if (en) enText else ru

internal fun Panel.localizedTitle(en: Boolean): String =
    when (this) {
        Panel.Models -> tr(en, "Выбор модели", "Select model")
        Panel.Providers -> tr(en, "Провайдеры", "Providers")
        Panel.Sandbox -> tr(en, "Linux-песочница", "Linux sandbox")
        Panel.Adb -> tr(en, "Беспроводной ADB (adb shell)", "Wireless ADB (adb shell)")
        Panel.Terminal -> tr(en, "Терминал", "Terminal")
        Panel.Projects -> tr(en, "Папка проекта", "Project folder")
        Panel.Settings -> tr(en, "Настройки", "Settings")
        Panel.Files -> tr(en, "Добавить в контекст", "Add to context")
        Panel.Workspace -> tr(en, "Файлы проекта", "Project files")
        Panel.Mode -> tr(en, "Режим работы", "Permission mode")
        Panel.Context -> tr(en, "Контекст", "Context")
        Panel.Usage -> tr(en, "Расход токенов", "Token usage")
        Panel.Effort -> tr(en, "Уровень рассуждения", "Reasoning effort")
        Panel.Tools -> tr(en, "Инструменты", "Tools")
        Panel.Diff -> tr(en, "Изменения Git", "Git diff")
        Panel.Memory -> tr(en, "Память FlashAgent", "FlashAgent memory")
        Panel.Rules -> tr(en, "Правила проекта", "Project rules")
        Panel.Export -> tr(en, "Экспорт в Markdown", "Export Markdown")
        Panel.Agents -> tr(en, "Субагенты", "Subagents")
        Panel.Goal -> tr(en, "Цель сессии", "Session goal")
        Panel.Skills -> tr(en, "Навыки (/skills)", "Skills (/skills)")
        Panel.Mcp -> tr(en, "Серверы MCP", "MCP servers")
        Panel.Notices -> tr(en, "Журнал событий", "Notices")
        Panel.Editor -> tr(en, "Редактор запроса", "Prompt editor")
        Panel.Prompt -> tr(en, "Системный промпт", "System prompt")
        Panel.Doctor -> tr(en, "Диагностика", "Diagnostics")
        Panel.Help -> tr(en, "Команды FlashAgent", "FlashAgent commands")
    }

internal fun Mode.localizedTitle(en: Boolean): String =
    when (this) {
        Mode.Manual -> tr(en, "С подтверждением", "Manual approval")
        Mode.Plan -> tr(en, "Планирование", "Plan only")
        Mode.Auto -> tr(en, "Автоправки", "Auto-edits")
        Mode.AcceptAll -> tr(en, "Автокоманды", "Accept All")
        Mode.Yolo -> "YOLO"
    }

internal fun Mode.localizedInfo(en: Boolean): String =
    when (this) {
        Mode.Manual ->
            tr(
                en,
                "Запрашивать подтверждение для каждой правки и команды.",
                "Ask confirmation before every file edit and command.",
            )
        Mode.Plan ->
            tr(
                en,
                "Только чтение и анализ. Правки и команды отключены.",
                "Read-only inspection and planning. Edits and commands disabled.",
            )
        Mode.Auto ->
            tr(
                en,
                "Правки применяются сразу, команды — после подтверждения.",
                "Edits apply automatically; commands still ask confirmation.",
            )
        Mode.AcceptAll ->
            tr(
                en,
                "Фильтр FlashAgent останавливает только потенциально опасные команды.",
                "Accept All · FlashAgent guard only pauses potentially dangerous commands.",
            )
        Mode.Yolo ->
            tr(
                en,
                "Все правки и команды выполняются без подтверждений.",
                "All edits and commands run without confirmation.",
            )
    }

internal fun ThemeMode.localizedTitle(en: Boolean): String =
    when (this) {
        ThemeMode.System -> tr(en, "Система", "System")
        ThemeMode.Light -> tr(en, "Светлая", "Light")
        ThemeMode.Dark -> tr(en, "Тёмная", "Dark")
    }

internal fun formatEffortLabel(effort: String, en: Boolean = true): String =
    when (effort.trim().lowercase()) {
        "auto", "" -> tr(en, "Авто", "Auto")
        "off", "none", "disabled" -> tr(en, "Выкл", "Off")
        "minimal", "min" -> tr(en, "Мин.", "Minimal")
        "low" -> tr(en, "Низкое", "Low")
        "medium", "med", "mid" -> tr(en, "Среднее", "Medium")
        "high" -> tr(en, "Высокое", "High")
        "xhigh", "x-high", "extra_high", "extrahigh" -> tr(en, "Экстра", "Extra High")
        "max" -> tr(en, "Макс.", "Max")
        else -> effort.trim().replaceFirstChar { it.uppercaseChar() }
    }

internal fun localizeBaseStyle(style: String, en: Boolean): String =
    when (style.trim()) {
        "Default", "" -> tr(en, "Обычный", "Default")
        "Professional" -> tr(en, "Деловой", "Professional")
        "Friendly" -> tr(en, "Дружелюбный", "Friendly")
        "Candid" -> tr(en, "Прямолинейный", "Candid")
        "Quirky" -> tr(en, "Необычный", "Quirky")
        "Efficient" -> tr(en, "Лаконичный", "Efficient")
        "Cynical" -> tr(en, "Циничный", "Cynical")
        "Cybersecurity" -> tr(en, "Кибербезопасность", "Cybersecurity")
        "Tsundere" -> tr(en, "Цундэрэ", "Tsundere")
        else -> style
    }

internal fun localizeSamplingPreset(preset: String, en: Boolean): String =
    when (preset.trim()) {
        "Coding", "" -> tr(en, "Код", "Coding")
        "MtpCoding" -> tr(en, "Код (MTP)", "MTP Coding")
        "Mtp" -> "MTP"
        "Chatting" -> tr(en, "Чат", "Chatting")
        "MtpChatting" -> tr(en, "Чат (MTP)", "MTP Chatting")
        "Precise" -> tr(en, "Точный", "Precise")
        "Gemma" -> "Gemma"
        "Custom" -> tr(en, "Свой", "Custom")
        else -> preset
    }

internal fun localizeUpdateChannel(channel: String, en: Boolean): String =
    when (channel.trim()) {
        "Stable" -> tr(en, "Стабильный", "Stable")
        "Beta" -> tr(en, "Бета", "Beta")
        else -> channel
    }

internal fun localizeNativeMessage(raw: String, en: Boolean): String {
    if (en) return raw
    val trimmed = raw.trim()
    return when {
        trimmed == "No workspace selected." -> "Папка проекта не выбрана."
        trimmed == "No changes." -> "Изменений нет."
        trimmed == "Git is unavailable. Install the Linux sandbox and git package." ->
            "Git недоступен. Установи Linux-песочницу и пакет git."
        trimmed == "git diff timed out." -> "Превышено время ожидания git diff."
        trimmed == "Provider is not configured." -> "Провайдер не настроен."
        trimmed == "No model selected." -> "Модель не выбрана."
        trimmed.startsWith("Stream error: ") -> "Ошибка потока: ${trimmed.removePrefix("Stream error: ")}"
        trimmed.startsWith("Request error: ") -> "Ошибка запроса: ${trimmed.removePrefix("Request error: ")}"
        trimmed.startsWith("OK · ") && trimmed.contains(" called ") && trimmed.contains(" in ") -> {
            trimmed
                .replace(" called ", " вызвала ")
                .replace(" in ", " за ")
                .replace(" ms", " мс")
        }
        trimmed.startsWith("Model ") && trimmed.contains(" replied with text and no tool call (") -> {
            trimmed
                .replaceFirst("Model ", "Модель ")
                .replace(" replied with text and no tool call (", " ответила текстом без вызова инструмента (")
                .replace(" ms)", " мс)")
        }
        else -> raw
    }
}
