package dev.flashagent.mobile

import android.os.Build
import android.os.Environment
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@Composable
internal fun SandboxSheet(vm: Demo) {
    val sandbox = vm.androidAgent?.sandbox ?: return
    val context = androidx.compose.ui.platform.LocalContext.current
    val en = LocalEnglish.current
    val scope = rememberCoroutineScope()
    var activeDistro by remember { mutableStateOf(LinuxDistro.byId("alpine")) }
    var installedIds by remember { mutableStateOf(emptySet<String>()) }
    var busyDistroId by remember { mutableStateOf<String?>(null) }
    var busyPkg by remember { mutableStateOf(false) }
    var status by remember { mutableStateOf<String?>(null) }
    var output by remember { mutableStateOf<String?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    var customPkg by remember { mutableStateOf("") }

    val activeInstalled = activeDistro.id in installedIds
    val anyBusy = busyDistroId != null || busyPkg

    suspend fun refreshStateAsync() {
        val (active, installed) =
            withContext(Dispatchers.IO) {
                sandbox.activeDistro to sandbox.installedDistros().map { it.id }.toSet()
            }
        activeDistro = active
        installedIds = installed
        vm.refreshSandbox()
    }

    LaunchedEffect(sandbox) {
        refreshStateAsync()
    }

    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        FlashCard(
            highlighted = activeInstalled,
            borderColor = if (activeInstalled) mint.copy(0.4f) else edge,
        ) {
            Row(
                Modifier.padding(14.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Glyph(
                    if (activeInstalled) Icons.Rounded.CheckCircle else Icons.Rounded.Terminal,
                    if (activeInstalled) mint else muted,
                )
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        Text(
                            if (activeInstalled) activeDistro.name else tr(en, "Linux-песочница", "Linux sandbox"),
                            fontWeight = FontWeight.SemiBold,
                            fontSize = 15.sp,
                        )
                        FlashBadge(
                            if (activeInstalled) "${sandbox.arch} · ${activeDistro.pkgMgr}"
                            else tr(en, "не установлена", "not installed"),
                            if (activeInstalled) mint else muted,
                        )
                    }
                    Text(
                        if (activeInstalled) {
                            tr(
                                en,
                                "run_shell работает в ${activeDistro.shortName} proot (/workspace) с полными правами и ${activeDistro.pkgMgr}. android_sh — нативный /system/bin/sh.",
                                "run_shell runs inside ${activeDistro.shortName} proot (/workspace) with full access and ${activeDistro.pkgMgr}. android_sh uses native /system/bin/sh.",
                            )
                        } else {
                            tr(
                                en,
                                "Выбери дистрибутив ниже. Alpine (~4 МБ) — рекомендуемый минимум для быстрой работы.",
                                "Choose a distro below. Alpine (~4 MB) is the recommended lightweight minimum.",
                            )
                        },
                        fontSize = 12.sp,
                        color = muted,
                        lineHeight = 17.sp,
                    )
                }
            }
        }

        if (activeInstalled) {
            FlashSectionLabel(tr(en, "Быстрая установка (${activeDistro.pkgMgr})", "Quick install (${activeDistro.pkgMgr})"))
            Row(
                Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                activeDistro.quickPackages.forEach { (label, pkgs) ->
                    FlashPill(label = label, icon = Icons.Rounded.Add, mono = true) {
                        if (anyBusy) return@FlashPill
                        busyPkg = true
                        error = null
                        output = null
                        scope.launch {
                            try {
                                val res = sandbox.installPackages(pkgs, activeDistro) { msg -> status = msg }
                                res.onSuccess {
                                    output = it
                                    status = tr(en, "Установлено: $label", "Installed: $label")
                                }.onFailure {
                                    error = it.message
                                    status = null
                                }
                            } finally {
                                busyPkg = false
                            }
                        }
                    }
                }
            }

            Row(
                Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.Bottom,
            ) {
                FlashField(
                    value = customPkg,
                    onValueChange = { customPkg = it },
                    label = tr(en, "Пакеты (${activeDistro.pkgMgr})", "Packages (${activeDistro.pkgMgr})"),
                    placeholder = "jq vim sqlite",
                    mono = true,
                    modifier = Modifier.weight(1f),
                )
                FlashButton(
                    text = activeDistro.pkgMgr,
                    primary = false,
                    enabled = !anyBusy && customPkg.isNotBlank(),
                ) {
                    val pkgs = customPkg.split(Regex("\\s+")).filter { it.isNotBlank() }
                    if (anyBusy || pkgs.isEmpty()) return@FlashButton
                    busyPkg = true
                    error = null
                    output = null
                    scope.launch {
                        try {
                            val res = sandbox.installPackages(pkgs, activeDistro) { msg -> status = msg }
                            res.onSuccess {
                                output = it
                                status = tr(en, "Пакеты установлены.", "Packages installed.")
                                customPkg = ""
                            }.onFailure {
                                error = it.message
                                status = null
                            }
                        } finally {
                            busyPkg = false
                        }
                    }
                }
            }

            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                FlashButton(
                    text = tr(en, "Открыть терминал", "Open terminal"),
                    primary = true,
                    icon = Icons.Rounded.Terminal,
                    modifier = Modifier.weight(1f),
                ) {
                    val ws = vm.chat.project.path.ifBlank { vm.workspacePath }
                    vm.panel = null
                    TerminalActivity.launch(context, ws, vm.activeDistroId)
                }
                FlashButton(
                    text = "ADB",
                    primary = false,
                    icon = Icons.Rounded.Wifi,
                ) {
                    vm.panel = Panel.Adb
                }
                FlashButton(
                    text = tr(en, "Проверить", "Check"),
                    primary = false,
                    enabled = !anyBusy,
                ) {
                    if (anyBusy) return@FlashButton
                    busyPkg = true
                    error = null
                    scope.launch {
                        try {
                            val res =
                                withContext(Dispatchers.IO) {
                                    runCatching { sandbox.exec(activeDistro.probeCommand(), distro = activeDistro) }
                                }
                            res.onSuccess {
                                output = it.output.trim()
                                status = tr(en, "Код выхода: ${it.exitCode}", "Exit code: ${it.exitCode}")
                            }.onFailure { error = it.message }
                        } finally {
                            busyPkg = false
                        }
                    }
                }
            }
        }

        status?.let { Text(it, fontSize = 12.5.sp, color = muted) }
        error?.let { Text(it, fontSize = 12.5.sp, color = MaterialTheme.colorScheme.error) }
        AnimatedVisibility(!output.isNullOrBlank()) {
            FlashCard(radius = FlashRadius.Code, backgroundColor = MaterialTheme.colorScheme.background) {
                Text(
                    output.orEmpty(),
                    Modifier.padding(12.dp),
                    fontFamily = FontFamily.Monospace,
                    fontSize = 12.sp,
                    lineHeight = 16.sp,
                    color = ink,
                )
            }
        }

        HorizontalDivider(color = edge)
        FlashSectionLabel(tr(en, "Дистрибутивы Linux", "Linux distributions"))
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            LinuxDistro.catalog.forEach { distro ->
                val isInst = distro.id in installedIds
                val isActive = isInst && activeDistro.id == distro.id
                val isBusyThis = busyDistroId == distro.id
                FlashCard(
                    highlighted = isActive,
                    borderColor = if (isActive) mint.copy(0.45f) else edge,
                    radius = 14.dp,
                ) {
                    Column(
                        Modifier.fillMaxWidth().padding(12.dp),
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Row(
                            Modifier.fillMaxWidth(),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                                Row(
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                                ) {
                                    Text(
                                        distro.name,
                                        fontSize = 14.sp,
                                        fontWeight = FontWeight.SemiBold,
                                        color = ink,
                                    )
                                    if (distro.recommended) {
                                        FlashBadge(
                                            tr(en, "рекоменд. минимум", "recommended min"),
                                            mint,
                                        )
                                    }
                                    if (isActive) {
                                        FlashBadge(tr(en, "активен", "active"), accent)
                                    }
                                }
                                Text(
                                    "${distro.sizeLabel} · ${distro.pkgMgr} · ${tr(en, distro.descRu, distro.descEn)}",
                                    fontSize = 11.5.sp,
                                    color = muted,
                                    lineHeight = 16.sp,
                                )
                            }
                        }
                        Row(
                            Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            if (!isInst) {
                                FlashButton(
                                    text =
                                        if (isBusyThis) tr(en, "Устанавливаю…", "Installing…")
                                        else tr(en, "Установить ${distro.shortName} (${distro.sizeLabel})", "Install ${distro.shortName} (${distro.sizeLabel})"),
                                    primary = distro.recommended && installedIds.isEmpty(),
                                    loading = isBusyThis,
                                    enabled = !anyBusy && sandbox.hasProot,
                                    icon = Icons.Rounded.Download,
                                    modifier = Modifier.weight(1f),
                                ) {
                                    if (anyBusy) return@FlashButton
                                    busyDistroId = distro.id
                                    error = null
                                    output = null
                                    scope.launch {
                                        try {
                                            val res = sandbox.install(distro) { msg -> status = msg }
                                            res.onSuccess {
                                                refreshStateAsync()
                                                output = it
                                                status = tr(en, "${distro.name} установлен и активирован.", "${distro.name} installed and activated.")
                                            }.onFailure {
                                                error = it.message ?: tr(en, "Ошибка установки ${distro.name}.", "Failed to install ${distro.name}.")
                                                status = null
                                            }
                                        } finally {
                                            busyDistroId = null
                                        }
                                    }
                                }
                            } else {
                                if (!isActive) {
                                    FlashButton(
                                        text = tr(en, "Активировать", "Activate"),
                                        primary = true,
                                        enabled = !anyBusy,
                                        modifier = Modifier.weight(1f),
                                    ) {
                                        if (anyBusy) return@FlashButton
                                        busyDistroId = distro.id
                                        scope.launch {
                                            try {
                                                withContext(Dispatchers.IO) { sandbox.setActiveDistro(distro) }
                                                refreshStateAsync()
                                                status = tr(en, "Активный дистрибутив: ${distro.name}", "Active distro: ${distro.name}")
                                            } finally {
                                                busyDistroId = null
                                            }
                                        }
                                    }
                                } else {
                                    FlashButton(
                                        text = tr(en, "Активен", "Active"),
                                        primary = false,
                                        enabled = false,
                                        icon = Icons.Rounded.Check,
                                        modifier = Modifier.weight(1f),
                                    ) {}
                                }
                                FlashButton(
                                    text = tr(en, "Удалить", "Remove"),
                                    primary = false,
                                    danger = true,
                                    enabled = !anyBusy,
                                ) {
                                    if (anyBusy) return@FlashButton
                                    busyDistroId = distro.id
                                    scope.launch {
                                        try {
                                            sandbox.remove(distro)
                                            refreshStateAsync()
                                            status = tr(en, "${distro.name} удалён.", "${distro.name} removed.")
                                            output = null
                                        } finally {
                                            busyDistroId = null
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

internal fun displayPath(path: String): String {
    if (path.isBlank()) return ""
    val ext =
        runCatching { Environment.getExternalStorageDirectory().absolutePath }
            .getOrDefault("/storage/emulated/0")
    return when {
        path == ext || path == "/storage/emulated/0" || path == "/sdcard" -> "~"
        path.startsWith("$ext/") -> "~/" + path.removePrefix("$ext/")
        path.startsWith("/storage/emulated/0/") -> "~/" + path.removePrefix("/storage/emulated/0/")
        path.startsWith("/sdcard/") -> "~/" + path.removePrefix("/sdcard/")
        else -> path
    }
}

internal fun expandPath(input: String): String {
    val trimmed = input.trim()
    val ext =
        runCatching { Environment.getExternalStorageDirectory().absolutePath }
            .getOrDefault("/storage/emulated/0")
    return when {
        trimmed == "~" -> ext
        trimmed.startsWith("~/") -> "$ext/" + trimmed.removePrefix("~/")
        else -> trimmed
    }
}

@Composable
internal fun ProjectsSheet(vm: Demo, close: () -> Unit) {
    val context = LocalContext.current
    val en = LocalEnglish.current
    val scope = rememberCoroutineScope()
    val lifecycleOwner = LocalLifecycleOwner.current
    val workspacesRoot = remember(context) { File(context.filesDir, "workspaces") }
    val extRoot = remember {
        runCatching { Environment.getExternalStorageDirectory().absolutePath }
            .getOrDefault("/storage/emulated/0")
    }
    var refresh by remember { mutableIntStateOf(0) }
    var newName by remember { mutableStateOf("") }
    var customPath by remember { mutableStateOf(displayPath(vm.chat.project.path.ifBlank { vm.workspacePath })) }
    var pathError by remember { mutableStateOf<String?>(null) }

    var hasAllFiles by remember {
        mutableStateOf(
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) Environment.isExternalStorageManager()
            else true
        )
    }

    DisposableEffect(lifecycleOwner) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_RESUME) {
                hasAllFiles =
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                        Environment.isExternalStorageManager()
                    } else {
                        true
                    }
            }
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        onDispose { lifecycleOwner.lifecycle.removeObserver(observer) }
    }

    var internalProjects by remember { mutableStateOf<List<File>>(emptyList()) }
    LaunchedEffect(refresh) {
        internalProjects =
            withContext(Dispatchers.IO) {
                workspacesRoot.mkdirs()
                File(workspacesRoot, "default").mkdirs()
                workspacesRoot
                    .listFiles()
                    ?.filter { it.isDirectory }
                    ?.sortedBy { it.name.lowercase() }
                    .orEmpty()
            }
    }

    val currentPath = vm.chat.project.path.ifBlank { vm.workspacePath }

    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        FlashCard(radius = FlashRadius.Control, backgroundColor = elevated) {
            Text(
                displayPath(currentPath),
                Modifier.padding(horizontal = 12.dp, vertical = 10.dp),
                fontSize = 12.5.sp,
                fontFamily = FontFamily.Monospace,
                color = ink,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
        }

        if (!hasAllFiles && Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            FlashCard(highlighted = true) {
                Row(
                    Modifier.padding(12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    Glyph(Icons.Rounded.FolderSpecial, accent)
                    Column(Modifier.weight(1f)) {
                        Text(tr(en, "Доступ ко всем файлам", "All files access"), fontWeight = FontWeight.Medium, fontSize = 14.sp)
                        Text(tr(en, "Нужен для папок в ~/...", "Needed for folders under ~/..."), fontSize = 12.sp, color = muted)
                    }
                    FlashButton(text = tr(en, "Выдать", "Grant"), primary = true) {
                        PermissionsHelper.openAllFilesSettings(context)
                    }
                }
            }
        }

        FlashSectionLabel(tr(en, "Проекты приложения", "App projects"))
        Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
            internalProjects.forEach { dir ->
                FlashRow(
                    icon = Icons.Rounded.FolderOpen,
                    title = dir.name,
                    info = tr(en, "Внутренняя папка", "Internal folder"),
                    selected = currentPath == dir.absolutePath,
                ) {
                    vm.selectWorkspace(dir)
                    close()
                }
            }
        }

        Row(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.Bottom,
        ) {
            FlashField(
                value = newName,
                onValueChange = {
                    newName = it
                    pathError = null
                },
                label = tr(en, "Новый проект", "New project"),
                placeholder = "my-app",
                mono = true,
                modifier = Modifier.weight(1f),
            )
            FlashButton(
                text = tr(en, "Создать", "Create"),
                primary = false,
                enabled = newName.isNotBlank(),
            ) {
                val safe = newName.trim().replace(Regex("[^a-zA-Z0-9._-]"), "_")
                if (safe.isEmpty() || safe == "." || safe == ".." || safe.startsWith(".")) {
                    pathError =
                        tr(
                            en,
                            "Некорректное имя проекта. Нельзя начинать с точки.",
                            "Invalid project name. Cannot be '.' / '..' or start with a dot.",
                        )
                    return@FlashButton
                }
                scope.launch {
                    val dir =
                        withContext(Dispatchers.IO) {
                            workspacesRoot.mkdirs()
                            File(workspacesRoot, safe).also { it.mkdirs() }
                        }
                    newName = ""
                    refresh++
                    vm.selectWorkspace(dir)
                    close()
                }
            }
        }

        HorizontalDivider(color = edge)
        FlashSectionLabel(tr(en, "Папки на телефоне (~)", "Phone folders (~)"))
        Row(
            Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            listOf("~" to "~", "~/Projects" to "~/Projects", "~/Download" to "~/Download", "~/Documents" to "~/Documents")
                .forEach { (label, targetPath) ->
                    FlashPill(
                        label = label,
                        icon = Icons.Rounded.SdStorage,
                        mono = true,
                        selected = customPath == targetPath,
                    ) {
                        customPath = targetPath
                        pathError = null
                    }
                }
        }

        val browseDir = remember(customPath) { File(expandPath(customPath)) }
        var subfolders by remember { mutableStateOf<List<File>>(emptyList()) }
        LaunchedEffect(customPath, refresh, hasAllFiles) {
            subfolders =
                withContext(Dispatchers.IO) {
                    if (!browseDir.isDirectory) emptyList()
                    else
                        runCatching {
                            browseDir
                                .listFiles()
                                ?.filter { it.isDirectory && !it.name.startsWith(".") }
                                ?.sortedBy { it.name.lowercase() }
                                ?.take(20)
                                .orEmpty()
                        }.getOrDefault(emptyList())
                }
        }
        val parentPath =
            remember(customPath, extRoot) {
                val p = browseDir.parentFile?.absolutePath
                if (
                    p != null &&
                        displayPath(customPath) != "~" &&
                        (p == extRoot || p.startsWith("$extRoot/"))
                ) {
                    displayPath(p)
                } else null
            }
        if (parentPath != null || subfolders.isNotEmpty()) {
            FlashCard(radius = FlashRadius.Control, backgroundColor = elevated) {
                Column(Modifier.fillMaxWidth().padding(vertical = 4.dp)) {
                    if (parentPath != null) {
                        FlashRow(
                            icon = Icons.Rounded.DriveFolderUpload,
                            title = "..",
                            info = tr(en, "Наверх ($parentPath)", "Up ($parentPath)"),
                        ) {
                            customPath = parentPath
                            pathError = null
                        }
                    }
                    subfolders.forEach { dir ->
                        val rel = displayPath(dir.absolutePath)
                        FlashRow(
                            icon = Icons.Rounded.Folder,
                            title = dir.name,
                            info = rel,
                            showChevron = true,
                        ) {
                            customPath = rel
                            pathError = null
                        }
                    }
                }
            }
        }

        Row(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.Bottom,
        ) {
            FlashField(
                value = customPath,
                onValueChange = {
                    customPath = it
                    pathError = null
                },
                label = tr(en, "Путь к папке (~/...)", "Folder path (~/...)"),
                mono = true,
                modifier = Modifier.weight(1f),
            )
            FlashButton(
                text = tr(en, "Открыть", "Open"),
                primary = true,
                enabled = customPath.isNotBlank(),
            ) {
                val target = File(expandPath(customPath))
                scope.launch {
                    val result =
                        withContext(Dispatchers.IO) {
                            when {
                                !target.exists() && !target.mkdirs() -> "no_access"
                                !target.isDirectory -> "not_dir"
                                else -> "ok"
                            }
                        }
                    when (result) {
                        "no_access" ->
                            pathError =
                                tr(
                                    en,
                                    "Не удалось открыть или создать папку. Проверь доступ к файлам.",
                                    "Could not open or create folder. Check file access permission.",
                                )
                        "not_dir" ->
                            pathError =
                                tr(
                                    en,
                                    "Указанный путь не является папкой.",
                                    "The specified path is not a folder.",
                                )
                        else -> {
                            vm.selectWorkspace(target)
                            close()
                        }
                    }
                }
            }
        }
        pathError?.let { Text(it, color = MaterialTheme.colorScheme.error, fontSize = 12.sp) }
    }
}
