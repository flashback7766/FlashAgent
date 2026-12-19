package dev.flashagent.mobile

import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight

internal data class SyntaxPalette(
    val keyword: Color,
    val string: Color,
    val comment: Color,
    val number: Color,
    val accent: Color,
    val diffAdd: Color,
    val diffRemove: Color,
)

@Composable
internal fun rememberHighlightedCode(code: String, language: String): AnnotatedString {
    val palette =
        SyntaxPalette(
            keyword = lilac,
            string = mint,
            comment = muted,
            number = warn,
            accent = accent,
            diffAdd = mint,
            diffRemove = androidx.compose.material3.MaterialTheme.colorScheme.error,
        )
    return remember(code, language, palette) { highlightCode(code, language, palette) }
}

internal fun highlightCode(code: String, language: String, p: SyntaxPalette): AnnotatedString {
    val lang = language.trim().lowercase()
    if (code.length > 24_000) return AnnotatedString(code)
    if (lang == "diff" || lang == "patch") return highlightDiff(code, p)
    return buildAnnotatedString {
        append(code)
        val n = code.length
        val hashComment =
            lang in setOf("py", "python", "sh", "bash", "zsh", "shell", "yaml", "yml", "toml", "rb", "ruby", "r", "dockerfile", "makefile")
        val dashComment = lang in setOf("sql", "lua", "haskell", "hs")
        val slashComment = !hashComment || lang in setOf("c", "cpp", "h", "hpp", "cs", "java", "kt", "kotlin", "rs", "rust", "js", "jsx", "ts", "tsx", "go", "swift", "dart", "php", "css", "scss", "jsonc")
        val isJson = lang == "json"
        val isShell = lang in setOf("sh", "bash", "zsh", "shell")
        val keywords = keywordsFor(lang)

        var i = 0
        while (i < n) {
            val c = code[i]

            // Line comments
            if (slashComment && c == '/' && i + 1 < n && code[i + 1] == '/') {
                val end = code.indexOf('\n', i).let { if (it < 0) n else it }
                addStyle(SpanStyle(color = p.comment, fontStyle = FontStyle.Italic), i, end)
                i = end
                continue
            }
            if (hashComment && c == '#') {
                val end = code.indexOf('\n', i).let { if (it < 0) n else it }
                addStyle(SpanStyle(color = p.comment, fontStyle = FontStyle.Italic), i, end)
                i = end
                continue
            }
            if (dashComment && c == '-' && i + 1 < n && code[i + 1] == '-') {
                val end = code.indexOf('\n', i).let { if (it < 0) n else it }
                addStyle(SpanStyle(color = p.comment, fontStyle = FontStyle.Italic), i, end)
                i = end
                continue
            }

            // Block comments /* ... */
            if (slashComment && c == '/' && i + 1 < n && code[i + 1] == '*') {
                val end = code.indexOf("*/", i + 2).let { if (it < 0) n else it + 2 }
                addStyle(SpanStyle(color = p.comment, fontStyle = FontStyle.Italic), i, end)
                i = end
                continue
            }

            // Strings ("...", '...', `...`)
            if (c == '"' || c == '\'' || c == '`') {
                val quote = c
                // Rust lifetime `'a` should not eat the rest of the line
                if (
                    quote == '\'' &&
                        lang in setOf("rs", "rust") &&
                        i + 2 < n &&
                        code[i + 1].isLetter() &&
                        code[i + 2] != '\''
                ) {
                    var j = i + 1
                    while (j < n && (code[j].isLetterOrDigit() || code[j] == '_')) j++
                    addStyle(SpanStyle(color = p.accent), i, j)
                    i = j
                    continue
                }
                var j = i + 1
                while (j < n) {
                    val ch = code[j]
                    if (ch == '\\' && quote != '`') {
                        j += 2
                        continue
                    }
                    if (ch == quote) {
                        j++
                        break
                    }
                    if (ch == '\n' && quote != '`') break
                    j++
                }
                val end = j.coerceAtMost(n)
                val isJsonKey =
                    isJson &&
                        quote == '"' &&
                        run {
                            var k = end
                            while (k < n && (code[k] == ' ' || code[k] == '\t')) k++
                            k < n && code[k] == ':'
                        }
                addStyle(SpanStyle(color = if (isJsonKey) p.accent else p.string), i, end)
                i = end
                continue
            }

            // Annotations (@Composable) or shell flags (--flag)
            if (c == '@' && i + 1 < n && code[i + 1].isLetter()) {
                var j = i + 1
                while (j < n && (code[j].isLetterOrDigit() || code[j] == '_')) j++
                addStyle(SpanStyle(color = p.accent), i, j)
                i = j
                continue
            }
            if (
                isShell &&
                    c == '-' &&
                    (i == 0 || code[i - 1].isWhitespace()) &&
                    i + 1 < n &&
                    (code[i + 1].isLetter() || code[i + 1] == '-')
            ) {
                var j = i + 1
                while (j < n && (code[j].isLetterOrDigit() || code[j] == '-' || code[j] == '_')) j++
                addStyle(SpanStyle(color = p.accent), i, j)
                i = j
                continue
            }

            // Numbers
            if (c.isDigit() && (i == 0 || !(code[i - 1].isLetterOrDigit() || code[i - 1] == '_'))) {
                var j = i + 1
                while (
                    j < n &&
                        (code[j].isLetterOrDigit() || code[j] == '.' || code[j] == '_')
                ) j++
                addStyle(SpanStyle(color = p.number), i, j)
                i = j
                continue
            }

            // Identifiers / keywords / types
            if (c.isLetter() || c == '_') {
                var j = i + 1
                while (j < n && (code[j].isLetterOrDigit() || code[j] == '_')) j++
                val word = code.substring(i, j)
                when {
                    word in keywords ->
                        addStyle(SpanStyle(color = p.keyword, fontWeight = FontWeight.Medium), i, j)
                    word == "true" || word == "false" || word == "null" || word == "nil" || word == "None" || word == "True" || word == "False" ->
                        addStyle(SpanStyle(color = p.number), i, j)
                    word.length > 1 && word[0].isUpperCase() && word.any { it.isLowerCase() } ->
                        addStyle(SpanStyle(color = p.accent), i, j)
                }
                i = j
                continue
            }

            i++
        }
    }
}

internal fun highlightDiff(text: String, p: SyntaxPalette): AnnotatedString =
    buildAnnotatedString {
        text.lineSequence().forEachIndexed { idx, line ->
            if (idx > 0) append('\n')
            val style =
                when {
                    line.startsWith("@@") || line.startsWith("diff ") || line.startsWith("index ") ->
                        SpanStyle(color = p.accent, fontWeight = FontWeight.Medium)
                    line.startsWith("+++") || line.startsWith("---") ->
                        SpanStyle(color = p.comment, fontWeight = FontWeight.Medium)
                    line.startsWith("+") -> SpanStyle(color = p.diffAdd)
                    line.startsWith("-") -> SpanStyle(color = p.diffRemove)
                    else -> SpanStyle()
                }
            val start = length
            append(line)
            if (style != SpanStyle()) addStyle(style, start, length)
        }
    }

internal fun guessLanguage(filename: String): String =
    when (filename.substringAfterLast('.', "").lowercase()) {
        "kt", "kts" -> "kotlin"
        "rs" -> "rust"
        "py" -> "python"
        "js", "mjs", "cjs" -> "js"
        "ts", "mts" -> "ts"
        "jsx" -> "jsx"
        "tsx" -> "tsx"
        "sh", "bash", "zsh" -> "bash"
        "json" -> "json"
        "toml" -> "toml"
        "yml", "yaml" -> "yaml"
        "xml", "html", "htm", "svg" -> "xml"
        "css", "scss" -> "css"
        "java" -> "java"
        "c", "h" -> "c"
        "cc", "cpp", "cxx", "hpp" -> "cpp"
        "go" -> "go"
        "sql" -> "sql"
        "diff", "patch" -> "diff"
        "gradle" -> "kotlin"
        else -> ""
    }

private fun keywordsFor(lang: String): Set<String> =
    when (lang) {
        "kt", "kotlin" ->
            setOf(
                "package", "import", "class", "interface", "object", "fun", "val", "var",
                "data", "sealed", "enum", "private", "public", "internal", "protected",
                "override", "open", "abstract", "companion", "suspend", "inline", "reified",
                "if", "else", "when", "for", "while", "do", "return", "break", "continue",
                "try", "catch", "finally", "throw", "in", "is", "as", "by", "this", "super",
            )
        "rs", "rust" ->
            setOf(
                "fn", "let", "mut", "pub", "struct", "enum", "impl", "trait", "mod", "use",
                "crate", "super", "self", "Self", "match", "if", "else", "for", "while",
                "loop", "in", "return", "break", "continue", "async", "await", "move",
                "where", "type", "const", "static", "unsafe", "extern", "ref", "as",
            )
        "py", "python" ->
            setOf(
                "def", "class", "import", "from", "as", "return", "yield", "if", "elif",
                "else", "for", "while", "break", "continue", "pass", "try", "except",
                "finally", "raise", "with", "async", "await", "lambda", "and", "or",
                "not", "in", "is", "global", "nonlocal", "del", "assert",
            )
        "js", "jsx", "ts", "tsx", "javascript", "typescript" ->
            setOf(
                "function", "const", "let", "var", "return", "if", "else", "switch", "case",
                "default", "for", "while", "do", "break", "continue", "class", "extends",
                "implements", "interface", "type", "import", "export", "from", "async",
                "await", "try", "catch", "finally", "throw", "new", "this", "typeof", "in", "of",
            )
        "sh", "bash", "zsh", "shell" ->
            setOf(
                "if", "then", "else", "elif", "fi", "for", "in", "do", "done", "while",
                "case", "esac", "function", "export", "local", "return", "exit", "set",
                "echo", "cd", "sudo", "apk", "git", "grep", "sed", "awk", "curl", "cat",
            )
        "go" ->
            setOf(
                "package", "import", "func", "type", "struct", "interface", "var", "const",
                "if", "else", "for", "range", "switch", "case", "default", "return", "defer",
                "go", "chan", "select", "map", "make", "new", "break", "continue",
            )
        "sql" ->
            setOf(
                "SELECT", "FROM", "WHERE", "INSERT", "INTO", "UPDATE", "DELETE", "CREATE",
                "TABLE", "DROP", "ALTER", "JOIN", "LEFT", "RIGHT", "INNER", "ON", "GROUP",
                "BY", "ORDER", "LIMIT", "AS", "AND", "OR", "NOT", "IN", "VALUES", "SET",
                "select", "from", "where", "insert", "into", "update", "delete", "create",
                "table", "join", "on", "group", "by", "order", "limit", "as", "and", "or",
            )
        else ->
            setOf(
                "fn", "fun", "def", "function", "class", "struct", "enum", "interface",
                "import", "export", "package", "return", "if", "else", "for", "while",
                "match", "switch", "try", "catch", "async", "await", "const", "let", "val", "var",
            )
    }
