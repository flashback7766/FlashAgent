package dev.flashagent.mobile

import android.content.ClipData
import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.*
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.NoteAdd
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.toClipEntry
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.io.File
import kotlinx.coroutines.*

internal fun workspaceFile(root: File, name: String): File {
    val dir = root.canonicalFile
    val file = File(dir, name)
    require(file.startsWith(dir) && file.canonicalFile == file && file.isFile)
    return file
}

internal fun importCopy(root: File, name: String, text: String): String {
    val base =
        File(name).name.filterNot(Char::isISOControl).trim().take(60).takeUnless {
            it.isBlank() || it.startsWith('.')
        } ?: "document.txt"
    for (n in 0..999) {
        val file = File(root, if (n == 0) base else "$n-$base")
        if (file.createNewFile()) {
            try {
                file.writeText(text)
                return file.name
            } catch (e: Exception) {
                file.delete()
                throw e
            }
        }
    }
    error("No free filename")
}

private fun workspaceDir(context: Context, chat: Chat, create: Boolean = true): File {
    val path = chat.project.path
    val dir = if (path.isNotBlank()) File(path) else File(context.filesDir, "workspaces/default")
    if (create) dir.mkdirs()
    return dir
}

private fun readAttachment(context: Context, uri: Uri): String {
    val bytes =
        context.contentResolver.openInputStream(uri)?.use { input ->
            val data = ByteArray(256 * 1024 + 1)
            var n = 0
            while (n < data.size) {
                val count = input.read(data, n, data.size - n)
                if (count < 0) break
                n += count
            }
            require(n < data.size)
            data.copyOf(n)
        } ?: error("Cannot open file")
    require(0.toByte() !in bytes)
    return bytes.decodeToString(throwOnInvalidSequence = true)
}

private fun formatFileSize(bytes: Long, en: Boolean): String =
    when {
        bytes >= 1024 * 1024 ->
            if (en) "%.1f MB".format(bytes / (1024f * 1024f))
            else "%.1f МБ".format(bytes / (1024f * 1024f))
        bytes >= 1024 ->
            if (en) "${bytes / 1024} KB"
            else "${bytes / 1024} КБ"
        else ->
            if (en) "$bytes B"
            else "$bytes Б"
    }

private fun isBinaryFile(file: File): Boolean {
    val buf = ByteArray(8192)
    val n = file.inputStream().use { it.read(buf) }
    if (n <= 0) return false
    for (i in 0 until n) {
        if (buf[i] == 0.toByte()) return true
    }
    return false
}

private data class GrepMatch(val path: String, val line: Int, val preview: String)

@Composable
internal fun PhoneFiles(chat: Chat, close: () -> Unit) {
    val context = LocalContext.current
    val en = LocalEnglish.current
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()
    val resolver = context.contentResolver
    var selected by rememberSaveable { mutableStateOf("") }
    var viewing by rememberSaveable { mutableStateOf<String?>(null) }
    var creating by remember { mutableStateOf(false) }
    var listRefresh by remember { mutableIntStateOf(0) }
    fun notify(text: String) = Toast.makeText(context, text, Toast.LENGTH_SHORT).show()

    val pick =
        rememberLauncherForActivityResult(OpenDocument()) { uri ->
            if (uri != null)
                scope.launch {
                    try {
                        val file =
                            withContext(Dispatchers.IO) {
                                val name =
                                    resolver
                                        .query(
                                            uri,
                                            arrayOf(OpenableColumns.DISPLAY_NAME),
                                            null,
                                            null,
                                            null,
                                        )
                                        ?.use { if (it.moveToFirst()) it.getString(0) else null }
                                        ?: "document.txt"
                                importCopy(
                                    workspaceDir(context, chat),
                                    name,
                                    readAttachment(context, uri),
                                )
                            }
                        chat.attachment = file
                        chat.document = null
                        notify(tr(en, "Копия добавлена · $file", "Copy added · $file"))
                        close()
                    } catch (e: CancellationException) {
                        throw e
                    } catch (e: Exception) {
                        notify(
                            tr(
                                en,
                                "Выбери текстовый файл UTF-8 до 256 КБ.",
                                "Select a UTF-8 text file up to 256 KB.",
                            )
                        )
                    }
                }
        }
    val save =
        rememberLauncherForActivityResult(CreateDocument("application/octet-stream")) { uri ->
            val name = selected
            if (uri != null)
                scope.launch {
                    try {
                        withContext(Dispatchers.IO) {
                            workspaceFile(workspaceDir(context, chat), name).inputStream().use { input ->
                                val out =
                                    runCatching { resolver.openOutputStream(uri, "wt") }.getOrNull()
                                        ?: runCatching { resolver.openOutputStream(uri, "w") }.getOrNull()
                                        ?: resolver.openOutputStream(uri)
                                requireNotNull(out).use { input.copyTo(it) }
                            }
                        }
                        notify(tr(en, "Копия сохранена", "Copy saved"))
                    } catch (e: CancellationException) {
                        throw e
                    } catch (e: Exception) {
                        notify(tr(en, "Не удалось сохранить файл.", "Could not save file."))
                    }
                }
        }

    // Create new file inline
    if (creating) {
        var fileName by remember { mutableStateOf("") }
        var body by remember { mutableStateOf("") }
        val wsDisplay = remember(chat.project.path) { displayPath(workspaceDir(context, chat, create = false).absolutePath) }
        Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
            FlashBackHeader(tr(en, "Новый файл", "New file"), wsDisplay) {
                creating = false
            }
            FlashField(
                value = fileName,
                onValueChange = { fileName = it },
                label = tr(en, "Путь файла", "File path"),
                placeholder = tr(en, "script.py или notes/todo.md", "script.py or notes/todo.md"),
                mono = true,
            )
            FlashField(
                value = body,
                onValueChange = { body = it },
                label = tr(en, "Содержимое", "Contents"),
                placeholder = "# ...",
                singleLine = false,
                minLines = 7,
                maxLines = 16,
                mono = true,
            )
            FlashButton(
                text = tr(en, "Создать файл", "Create file"),
                icon = Icons.Rounded.Add,
                enabled = fileName.isNotBlank() && !fileName.contains(".."),
                modifier = Modifier.fillMaxWidth(),
            ) {
                val rel = fileName.trim().removePrefix("/")
                scope.launch {
                    val created =
                        withContext(Dispatchers.IO) {
                            runCatching {
                                val root = workspaceDir(context, chat).canonicalFile
                                val rootPrefix = root.path + File.separator
                                val target = File(root, rel)
                                val canonical = target.canonicalFile
                                require(canonical.path.startsWith(rootPrefix))
                                canonical.parentFile?.mkdirs()
                                canonical.writeText(body)
                                canonical.relativeTo(root).path
                            }.getOrNull()
                        }
                    if (created != null) {
                        creating = false
                        listRefresh++
                        viewing = created
                        notify(tr(en, "Создан · $created", "Created · $created"))
                    } else {
                        notify(tr(en, "Некорректный путь файла.", "Invalid file path."))
                    }
                }
            }
        }
        return
    }

    // Inline syntax-highlighted file preview + Markdown render + inline editor + delete
    val openFile = viewing
    if (openFile != null) {
        var reloadTick by remember(openFile) { mutableIntStateOf(0) }
        var editing by remember(openFile) { mutableStateOf(false) }
        var renderMd by remember(openFile) { mutableStateOf(openFile.endsWith(".md", ignoreCase = true)) }
        var deleteArmed by remember(openFile) { mutableStateOf(false) }
        var editBuffer by remember(openFile) { mutableStateOf("") }
        var saving by remember(openFile) { mutableStateOf(false) }
        val isMarkdown = openFile.endsWith(".md", ignoreCase = true)
        val preview by
            produceState<Pair<String?, Long>?>(null, openFile, reloadTick) {
                value =
                    withContext(Dispatchers.IO) {
                        runCatching {
                            val f = workspaceFile(workspaceDir(context, chat), openFile)
                            val size = f.length()
                            if (size > 256 * 1024) {
                                null to size
                            } else {
                                val bytes = f.readBytes()
                                if (0.toByte() in bytes) null to size
                                else bytes.decodeToString(throwOnInvalidSequence = true) to size
                            }
                        }.getOrNull()
                    }
            }
        Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
            FlashBackHeader(
                title = openFile.substringAfterLast('/'),
                subtitle = if (editing) tr(en, "Редактирование · $openFile", "Editing · $openFile") else openFile,
                onBack = {
                    if (editing) editing = false else viewing = null
                },
            )
            if (editing) {
                FlashField(
                    value = editBuffer,
                    onValueChange = { editBuffer = it },
                    singleLine = false,
                    minLines = 10,
                    maxLines = 22,
                    mono = true,
                )
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    FlashButton(
                        text = tr(en, "Отмена", "Cancel"),
                        primary = false,
                        modifier = Modifier.weight(1f),
                    ) {
                        editing = false
                    }
                    FlashButton(
                        text = if (saving) tr(en, "Сохраняю…", "Saving…") else tr(en, "Сохранить", "Save"),
                        primary = true,
                        loading = saving,
                        enabled = !saving,
                        modifier = Modifier.weight(1f),
                    ) {
                        saving = true
                        scope.launch {
                            val ok =
                                withContext(Dispatchers.IO) {
                                    runCatching {
                                        workspaceFile(workspaceDir(context, chat), openFile)
                                            .writeText(editBuffer)
                                    }.isSuccess
                                }
                            saving = false
                            if (ok) {
                                editing = false
                                reloadTick++
                                notify(tr(en, "Файл сохранён", "File saved"))
                            } else {
                                notify(tr(en, "Не удалось записать файл.", "Could not write file."))
                            }
                        }
                    }
                }
            } else {
                Row(
                    Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    if (preview?.first != null) {
                        FlashPill(
                            label = tr(en, "Прикрепить", "Attach"),
                            icon = Icons.Rounded.AttachFile,
                            selected = true,
                        ) {
                            chat.attachment = openFile
                            chat.document = null
                            notify(tr(en, "Прикреплён · $openFile", "Attached · $openFile"))
                            close()
                        }
                        FlashPill(
                            label = tr(en, "Править", "Edit"),
                            icon = Icons.Rounded.Edit,
                        ) {
                            editBuffer = preview?.first.orEmpty()
                            editing = true
                        }
                        if (isMarkdown) {
                            FlashPill(
                                label = if (renderMd) tr(en, "Код", "Source") else tr(en, "Превью", "Preview"),
                                icon = if (renderMd) Icons.Rounded.Code else Icons.Rounded.Visibility,
                            ) {
                                renderMd = !renderMd
                            }
                        }
                        FlashPill(
                            label = tr(en, "Копировать", "Copy"),
                            icon = Icons.Rounded.ContentCopy,
                        ) {
                            scope.launch {
                                clipboard.setClipEntry(
                                    ClipData.newPlainText(openFile, preview?.first.orEmpty()).toClipEntry()
                                )
                                notify(tr(en, "Скопировано", "Copied"))
                            }
                        }
                    }
                    FlashPill(
                        label = tr(en, "Экспорт", "Export"),
                        icon = Icons.Rounded.Download,
                    ) {
                        selected = openFile
                        save.launch(File(openFile).name)
                    }
                    FlashPill(
                        label = if (deleteArmed) tr(en, "Удалить?", "Delete?") else tr(en, "Удалить", "Delete"),
                        icon = Icons.Rounded.DeleteOutline,
                        iconTint = if (deleteArmed) MaterialTheme.colorScheme.error else muted,
                    ) {
                        if (!deleteArmed) {
                            deleteArmed = true
                        } else {
                            scope.launch {
                                val deleted =
                                    withContext(Dispatchers.IO) {
                                        runCatching {
                                            workspaceFile(workspaceDir(context, chat), openFile).delete()
                                        }.getOrDefault(false)
                                    }
                                if (deleted) {
                                    viewing = null
                                    listRefresh++
                                    notify(tr(en, "Файл удалён", "File deleted"))
                                } else {
                                    deleteArmed = false
                                    notify(tr(en, "Не удалось удалить файл.", "Could not delete file."))
                                }
                            }
                        }
                    }
                }
                when {
                    preview == null ->
                        Text(tr(en, "Читаю файл…", "Reading file…"), Modifier.padding(12.dp), color = muted, fontSize = 13.sp)
                    preview?.first == null ->
                        FlashCard(radius = FlashRadius.Code, backgroundColor = elevated) {
                            Text(
                                tr(
                                    en,
                                    "Бинарный файл или размер > 256 КБ (${formatFileSize(preview?.second ?: 0L, en)}). Можно сохранить копию.",
                                    "Binary file or larger than 256 KB (${formatFileSize(preview?.second ?: 0L, en)}). You can export a copy.",
                                ),
                                Modifier.padding(13.dp),
                                color = muted,
                                fontSize = 13.sp,
                                lineHeight = 19.sp,
                            )
                        }
                    isMarkdown && renderMd -> {
                        FlashCard(radius = FlashRadius.Code, backgroundColor = panel, borderColor = edge) {
                            Box(Modifier.fillMaxWidth().padding(13.dp)) {
                                ReplyText(preview!!.first!!)
                            }
                        }
                    }
                    else -> {
                        val text = preview!!.first!!
                        val highlighted = rememberHighlightedCode(text, guessLanguage(openFile))
                        FlashCard(radius = FlashRadius.Code, backgroundColor = panel, borderColor = edge) {
                            SelectionContainer {
                                Text(
                                    highlighted,
                                    Modifier.fillMaxWidth()
                                        .heightIn(max = 360.dp)
                                        .verticalScroll(rememberScrollState())
                                        .horizontalScroll(rememberScrollState())
                                        .padding(13.dp),
                                    fontFamily = FontFamily.Monospace,
                                    fontSize = 12.sp,
                                    lineHeight = 18.sp,
                                    color = ink,
                                    softWrap = false,
                                )
                            }
                        }
                    }
                }
            }
        }
        return
    }

    var grepMode by remember { mutableStateOf(false) }
    var query by remember { mutableStateOf("") }

    Column(verticalArrangement = Arrangement.spacedBy(9.dp)) {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            FlashButton(
                text = tr(en, "Новый файл", "New file"),
                primary = false,
                icon = Icons.AutoMirrored.Rounded.NoteAdd,
                modifier = Modifier.weight(1f),
            ) {
                creating = true
            }
            FlashButton(
                text = tr(en, "Импорт", "Import"),
                primary = false,
                icon = Icons.Rounded.UploadFile,
                modifier = Modifier.weight(1f),
            ) {
                pick.launch(arrayOf("*/*"))
            }
        }

        FlashSegment(
            options = listOf(false to tr(en, "Имена файлов", "Filenames"), true to tr(en, "Поиск внутри (grep)", "Search text (grep)")),
            selected = grepMode,
            onSelect = { grepMode = it },
        )

        val files by
            produceState<List<Pair<String, Long>>?>(null, listRefresh) {
                value =
                    withContext(Dispatchers.IO) {
                        runCatching {
                                val root = workspaceDir(context, chat).canonicalFile
                                root
                                    .walkTopDown()
                                    .maxDepth(12)
                                    .onEnter {
                                        it.canonicalFile == it &&
                                            !it.name.startsWith(".") &&
                                            it.name != "node_modules" &&
                                            it.name != "target" &&
                                            it.name != "build"
                                    }
                                    .filter { it.isFile && it.canonicalFile == it }
                                    .take(512)
                                    .map { it.relativeTo(root).path to it.length() }
                                    .sortedBy { it.first.lowercase() }
                                    .toList()
                            }
                            .getOrDefault(emptyList())
                    }
            }

        FlashField(
            value = query,
            onValueChange = { query = it },
            placeholder =
                if (grepMode) tr(en, "Найти текст в файлах (от 2 симв.)…", "Search text in files (2+ chars)…")
                else tr(en, "Фильтр файлов (${files?.size ?: 0})…", "Filter files (${files?.size ?: 0})…"),
            leadingIcon = Icons.Rounded.Search,
            mono = true,
        )

        if (grepMode) {
            val grepHits by
                produceState<List<GrepMatch>?>(emptyList(), query, files) {
                    val needle = query.trim()
                    if (needle.length < 2) {
                        value = emptyList()
                        return@produceState
                    }
                    value = null
                    delay(180)
                    value =
                        withContext(Dispatchers.IO) {
                            val root = workspaceDir(context, chat).canonicalFile
                            val out = mutableListOf<GrepMatch>()
                            for ((rel, size) in files.orEmpty()) {
                                if (size > 256 * 1024 || out.size >= 40) continue
                                val f = File(root, rel)
                                val binary = runCatching { isBinaryFile(f) }.getOrDefault(true)
                                if (binary) continue
                                runCatching {
                                    f.bufferedReader(Charsets.UTF_8).useLines { lines ->
                                        lines.forEachIndexed { idx, line ->
                                            if (out.size < 40 && line.contains(needle, ignoreCase = true)) {
                                                out += GrepMatch(rel, idx + 1, line.trim().take(120))
                                            }
                                        }
                                    }
                                }
                            }
                            out
                        }
                }
            when {
                query.trim().length < 2 ->
                    Text(
                        tr(
                            en,
                            "Введи минимум 2 символа для поиска по содержимому.",
                            "Enter at least 2 characters to search file contents.",
                        ),
                        color = muted,
                        fontSize = 13.sp,
                    )
                grepHits == null ->
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        CircularProgressIndicator(Modifier.size(15.dp), strokeWidth = 1.8.dp, color = accent)
                        Text(tr(en, "Ищу совпадения…", "Searching…"), color = muted, fontSize = 13.sp)
                    }
                grepHits.isNullOrEmpty() ->
                    Text(tr(en, "Совпадений не найдено.", "No matches found."), color = muted, fontSize = 13.sp)
                else ->
                    grepHits!!.forEach { hit ->
                        FlashRow(
                            icon = Icons.Rounded.FindInPage,
                            title = "${hit.path}:${hit.line}",
                            info = hit.preview,
                            showChevron = true,
                        ) {
                            viewing = hit.path
                        }
                    }
            }
        } else {
            files
                ?.filter { it.first.contains(query.trim(), ignoreCase = true) }
                ?.take(40)
                ?.forEach { (name, size) ->
                    FlashRow(
                        icon = Icons.Rounded.Description,
                        title = name.substringAfterLast('/'),
                        info = name.substringBeforeLast('/', "").ifBlank { tr(en, "Корень проекта", "Project root") },
                        trailing = formatFileSize(size, en),
                        showChevron = true,
                    ) {
                        viewing = name
                    }
                }
            if (files?.isEmpty() == true) {
                Text(
                    tr(en, "В папке пока нет файлов.", "No files in this folder yet."),
                    Modifier.padding(horizontal = 6.dp, vertical = 10.dp),
                    color = muted,
                    fontSize = 13.5.sp,
                )
            }
        }
    }
}
