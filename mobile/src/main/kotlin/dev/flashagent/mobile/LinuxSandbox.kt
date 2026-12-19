package dev.flashagent.mobile

import android.content.Context
import android.os.Build
import android.system.Os
import java.io.BufferedInputStream
import java.io.EOFException
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.URL
import java.util.zip.GZIPInputStream
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONObject
import org.tukaani.xz.XZInputStream

data class LinuxDistro(
    val id: String,
    val name: String,
    val shortName: String,
    val sizeLabel: String,
    val pkgMgr: String,
    val descRu: String,
    val descEn: String,
    val recommended: Boolean = false,
    val quickPackages: List<Pair<String, List<String>>>,
) {
    fun installCommand(packages: List<String>): String {
        val joined = packages.joinToString(" ")
        return when (pkgMgr) {
            "apt-get" ->
                "export DEBIAN_FRONTEND=noninteractive && apt-get update && apt-get install -y $joined"
            "pacman" -> "pacman -Sy --noconfirm $joined"
            "dnf" -> "dnf install -y $joined"
            else -> "apk add --no-cache $joined"
        }
    }

    fun checkCommand(): String =
        when (pkgMgr) {
            "apt-get" -> "uname -sm && (cat /etc/os-release | head -n 2) && apt-get --version | head -n 1"
            "pacman" -> "uname -sm && pacman --version | head -n 1"
            "dnf" -> "uname -sm && dnf --version | head -n 1"
            else -> "uname -sm && apk --version"
        }

    fun probeCommand(): String =
        when (pkgMgr) {
            "apt-get" -> "uname -a && apt-get --version | head -n 1 && which git python3 node 2>/dev/null || true"
            "pacman" -> "uname -a && pacman --version | head -n 1 && which git python3 node 2>/dev/null || true"
            "dnf" -> "uname -a && dnf --version | head -n 1 && which git python3 node 2>/dev/null || true"
            else -> "uname -a && apk --version && which git python3 node 2>/dev/null || true"
        }

    companion object {
        val catalog: List<LinuxDistro> =
            listOf(
                LinuxDistro(
                    id = "alpine",
                    name = "Alpine Linux",
                    shortName = "Alpine",
                    sizeLabel = "~4 MB",
                    pkgMgr = "apk",
                    descRu = "Ультралёгкий musl-образ. Идеально для большинства задач.",
                    descEn = "Ultra-lightweight musl rootfs. Ideal for most tasks.",
                    recommended = true,
                    quickPackages =
                        listOf(
                            "git + curl" to listOf("git", "curl", "ca-certificates", "bash"),
                            "python3" to listOf("python3", "py3-pip"),
                            "nodejs" to listOf("nodejs", "npm"),
                            "build-base" to listOf("build-base"),
                            "ripgrep + fd" to listOf("ripgrep", "fd"),
                        ),
                ),
                LinuxDistro(
                    id = "debian",
                    name = "Debian Trixie",
                    shortName = "Debian",
                    sizeLabel = "~90 MB",
                    pkgMgr = "apt-get",
                    descRu = "Классический glibc-дистрибутив с огромной базой apt.",
                    descEn = "Classic glibc distro with the full Debian apt ecosystem.",
                    quickPackages =
                        listOf(
                            "git + curl" to listOf("git", "curl", "ca-certificates"),
                            "python3" to listOf("python3", "python3-pip"),
                            "nodejs" to listOf("nodejs", "npm"),
                            "build-essential" to listOf("build-essential"),
                            "ripgrep + fd" to listOf("ripgrep", "fd-find"),
                        ),
                ),
                LinuxDistro(
                    id = "ubuntu",
                    name = "Ubuntu 24.04",
                    shortName = "Ubuntu",
                    sizeLabel = "~125 MB",
                    pkgMgr = "apt-get",
                    descRu = "Популярная база Noble LTS с привычными пакетами apt.",
                    descEn = "Popular Noble LTS base with familiar apt packages.",
                    quickPackages =
                        listOf(
                            "git + curl" to listOf("git", "curl", "ca-certificates"),
                            "python3" to listOf("python3", "python3-pip"),
                            "nodejs" to listOf("nodejs", "npm"),
                            "build-essential" to listOf("build-essential"),
                            "ripgrep + fd" to listOf("ripgrep", "fd-find"),
                        ),
                ),
                LinuxDistro(
                    id = "arch",
                    name = "Arch Linux",
                    shortName = "Arch",
                    sizeLabel = "~175 MB",
                    pkgMgr = "pacman",
                    descRu = "Rolling-релиз со свежайшими версиями инструментов и pacman.",
                    descEn = "Rolling release with bleeding-edge tools and pacman.",
                    quickPackages =
                        listOf(
                            "git + curl" to listOf("git", "curl", "ca-certificates"),
                            "python" to listOf("python", "python-pip"),
                            "nodejs" to listOf("nodejs", "npm"),
                            "base-devel" to listOf("base-devel"),
                            "ripgrep + fd" to listOf("ripgrep", "fd"),
                        ),
                ),
                LinuxDistro(
                    id = "kali",
                    name = "Kali Linux",
                    shortName = "Kali",
                    sizeLabel = "~120 MB",
                    pkgMgr = "apt-get",
                    descRu = "Минимальный NetHunter rootfs для безопасности и сетевых утилит.",
                    descEn = "Minimal NetHunter rootfs for security and network tooling.",
                    quickPackages =
                        listOf(
                            "git + curl" to listOf("git", "curl", "ca-certificates"),
                            "python3" to listOf("python3", "python3-pip"),
                            "nmap + netcat" to listOf("nmap", "netcat-openbsd"),
                            "ripgrep + jq" to listOf("ripgrep", "jq"),
                        ),
                ),
                LinuxDistro(
                    id = "fedora",
                    name = "Fedora 44",
                    shortName = "Fedora",
                    sizeLabel = "~90 MB",
                    pkgMgr = "dnf",
                    descRu = "Современный RPM-дистрибутив с dnf и свежими библиотеками.",
                    descEn = "Modern RPM distro with dnf and up-to-date libraries.",
                    quickPackages =
                        listOf(
                            "git + curl" to listOf("git", "curl", "ca-certificates"),
                            "python3" to listOf("python3", "python3-pip"),
                            "nodejs" to listOf("nodejs", "npm"),
                            "gcc + make" to listOf("gcc", "make"),
                            "ripgrep + fd" to listOf("ripgrep", "fd-find"),
                        ),
                ),
            )

        fun byId(id: String): LinuxDistro =
            catalog.firstOrNull { it.id.equals(id.trim(), ignoreCase = true) } ?: catalog.first()
    }
}

/**
 * Manages one or more Linux rootfs sandboxes (Alpine recommended minimum, Debian, Ubuntu,
 * Arch, Kali, Fedora) executed through `proot` inside the app's private directory.
 */
class LinuxSandbox(private val context: Context) {
    private val baseDir = File(context.filesDir, "linux")
    private val legacyRootfs = File(baseDir, "rootfs")
    private val distrosDir = File(baseDir, "distros")
    private val activeFile = File(baseDir, "active_distro")
    val tmpDir = File(baseDir, "tmp")
    private val libDir = File(context.applicationInfo.nativeLibraryDir)
    val prootBin = File(libDir, "libproot.so")
    val loaderBin = File(libDir, "libproot_loader.so")

    val hasProot: Boolean
        get() = prootBin.isFile && loaderBin.isFile

    val activeDistro: LinuxDistro
        get() {
            val saved = runCatching { activeFile.readText().trim() }.getOrDefault("")
            if (saved.isNotEmpty()) return LinuxDistro.byId(saved)
            return LinuxDistro.byId("alpine")
        }

    fun rootfsFor(distro: LinuxDistro): File {
        if (distro.id == "alpine") {
            val migrated = File(distrosDir, "alpine")
            if (isRootfsPresent(migrated, distro)) return migrated
            if (legacyRootfs.isDirectory && isRootfsPresent(legacyRootfs, distro)) {
                return legacyRootfs
            }
            return migrated
        }
        return File(distrosDir, distro.id)
    }

    val rootfs: File
        get() = rootfsFor(activeDistro)

    fun isInstalled(distro: LinuxDistro): Boolean {
        if (!hasProot) return false
        return isRootfsPresent(rootfsFor(distro), distro)
    }

    private fun isRootfsPresent(dir: File, distro: LinuxDistro): Boolean {
        if (!dir.isDirectory) return false
        val hasShell =
            File(dir, "bin/busybox").isFile ||
                File(dir, "bin/bash").isFile ||
                File(dir, "usr/bin/bash").isFile ||
                isSymlink(File(dir, "bin/sh")) ||
                isSymlink(File(dir, "usr/bin/sh"))
        if (!hasShell) return false
        val hasPkg =
            when (distro.pkgMgr) {
                "apt-get" ->
                    File(dir, "usr/bin/apt-get").isFile ||
                        File(dir, "bin/apt-get").isFile ||
                        isSymlink(File(dir, "usr/bin/apt-get"))
                "pacman" ->
                    File(dir, "usr/bin/pacman").isFile ||
                        isSymlink(File(dir, "usr/bin/pacman"))
                "dnf" ->
                    File(dir, "usr/bin/dnf").isFile ||
                        File(dir, "usr/bin/dnf5").isFile ||
                        isSymlink(File(dir, "usr/bin/dnf")) ||
                        isSymlink(File(dir, "usr/bin/dnf5"))
                else ->
                    File(dir, "sbin/apk").isFile ||
                        File(dir, "usr/sbin/apk").isFile ||
                        isSymlink(File(dir, "sbin/apk"))
            }
        return hasPkg || File(dir, "etc/os-release").isFile || isSymlink(File(dir, "etc/os-release"))
    }

    val isInstalled: Boolean
        get() = isInstalled(activeDistro)

    fun installedDistros(): List<LinuxDistro> = LinuxDistro.catalog.filter { isInstalled(it) }

    fun setActiveDistro(distro: LinuxDistro) {
        baseDir.mkdirs()
        activeFile.writeText(distro.id)
    }

    val arch: String
        get() {
            val primary = Build.SUPPORTED_ABIS.firstOrNull().orEmpty()
            return when {
                primary == "x86_64" -> "x86_64"
                primary.startsWith("arm64") -> "aarch64"
                Build.SUPPORTED_ABIS.any { it == "x86_64" } -> "x86_64"
                Build.SUPPORTED_ABIS.any { it.startsWith("arm64") } -> "aarch64"
                else -> "aarch64"
            }
        }

    private val lxcArch: String
        get() = if (arch == "x86_64") "amd64" else "arm64"

    fun envJson(): JSONObject {
        val current = activeDistro
        val dir = rootfsFor(current)
        if (!isInstalled(current)) return JSONObject()
        tmpDir.mkdirs()
        ensureProotCompat(dir, current)
        return JSONObject()
            .put("proot", prootBin.absolutePath)
            .put("rootfs", dir.absolutePath)
            .put("libdir", libDir.absolutePath)
            .put("tmp", tmpDir.absolutePath)
            .put("distro", current.name)
    }

    suspend fun install(
        distro: LinuxDistro = activeDistro,
        onStatus: (String) -> Unit,
    ): Result<String> =
        withContext(Dispatchers.IO) {
            runCatching {
                val en = appLanguageEnglish
                check(hasProot) {
                    tr(
                        en,
                        "Бинарник proot не найден в APK (${libDir.absolutePath})",
                        "proot binary not found in APK (${libDir.absolutePath})",
                    )
                }
                baseDir.mkdirs()
                distrosDir.mkdirs()
                tmpDir.mkdirs()

                val targetDir =
                    if (distro.id == "alpine" && legacyRootfs.isDirectory && !File(distrosDir, "alpine").exists()) {
                        legacyRootfs
                    } else {
                        File(distrosDir, distro.id)
                    }
                val stagingDir = File(targetDir.parentFile ?: distrosDir, "${distro.id}.tmp")
                val backupDir = File(targetDir.parentFile ?: distrosDir, "${distro.id}.bak")

                val downloadUrl = resolveDownloadUrl(distro, en, onStatus)
                val fileName = downloadUrl.substringAfterLast('/').ifBlank { "${distro.id}-rootfs.tar.xz" }
                val archive = File(context.cacheDir, fileName)

                try {
                    onStatus(
                        tr(
                            en,
                            "Скачиваю $fileName (${distro.sizeLabel})…",
                            "Downloading $fileName (${distro.sizeLabel})…",
                        )
                    )
                    downloadFile(downloadUrl, archive, en) { pct ->
                        onStatus(
                            tr(
                                en,
                                "Скачиваю ${distro.shortName}… $pct%",
                                "Downloading ${distro.shortName}… $pct%",
                            )
                        )
                    }

                    onStatus(tr(en, "Распаковываю ${distro.name}…", "Extracting ${distro.name}…"))
                    if (stagingDir.exists()) stagingDir.deleteRecursively()
                    stagingDir.mkdirs()
                    extractTar(archive, stagingDir, fileName.endsWith(".gz", ignoreCase = true))
                    normalizeSingleTopDir(stagingDir)
                    configureRootfs(stagingDir, distro)

                    // Swap staging dir into targetDir atomically (with rollback on rename failure).
                    if (backupDir.exists()) backupDir.deleteRecursively()
                    val hadTarget = targetDir.exists()
                    if (hadTarget && !targetDir.renameTo(backupDir)) {
                        targetDir.deleteRecursively()
                    }
                    if (!stagingDir.renameTo(targetDir)) {
                        if (backupDir.exists()) backupDir.renameTo(targetDir)
                        error(
                            tr(
                                en,
                                "Не удалось переместить распакованный образ ${distro.name}.",
                                "Failed to move extracted rootfs for ${distro.name}.",
                            )
                        )
                    }
                    if (backupDir.exists()) backupDir.deleteRecursively()
                    setActiveDistro(distro)
                } finally {
                    archive.delete()
                    if (stagingDir.exists()) stagingDir.deleteRecursively()
                }

                onStatus(tr(en, "Проверяю ${distro.name}…", "Verifying ${distro.name}…"))
                val check = exec(distro.checkCommand(), distro = distro)
                if (check.exitCode != 0) {
                    error(
                        tr(
                            en,
                            "Песочница ${distro.name} не запустилась (код ${check.exitCode}): ${check.output.take(300)}",
                            "${distro.name} sandbox failed to start (exit ${check.exitCode}): ${check.output.take(300)}",
                        )
                    )
                }
                check.output.trim()
            }
        }

    private fun resolveDownloadUrl(distro: LinuxDistro, en: Boolean, onStatus: (String) -> Unit): String {
        val targetArch = arch
        val lxc = lxcArch
        onStatus(
            tr(
                en,
                "Ищу свежий образ ${distro.name} ($targetArch)…",
                "Finding latest ${distro.name} image ($targetArch)…",
            )
        )
        return when (distro.id) {
            "alpine" -> {
                val baseUrl = "https://dl-cdn.alpinelinux.org/alpine/latest-stable/releases/$targetArch"
                val yaml = fetchText("$baseUrl/latest-releases.yaml", en)
                val fileName =
                    Regex("""file:\s*(alpine-minirootfs-[^\s]+\.tar\.gz)""")
                        .find(yaml)
                        ?.groupValues
                        ?.getOrNull(1)
                        ?: error(
                            tr(
                                en,
                                "Не удалось определить файл Alpine minirootfs",
                                "Could not determine Alpine minirootfs filename",
                            )
                        )
                "$baseUrl/$fileName"
            }
            "kali" -> {
                val direct =
                    "https://kali.download/nethunter-images/current/rootfs/kali-nethunter-rootfs-minimal-$lxc.tar.xz"
                if (urlReachable(direct)) direct
                else resolveLxcImageUrl("kali", "current", lxc, en)
            }
            "debian" -> resolveLxcImageUrl("debian", "trixie", lxc, en)
            "ubuntu" -> resolveLxcImageUrl("ubuntu", "noble", lxc, en)
            "arch" -> resolveLxcImageUrl("archlinux", "current", lxc, en)
            "fedora" -> resolveLxcImageUrl("fedora", "44", lxc, en)
            else ->
                error(
                    tr(
                        en,
                        "Неизвестный дистрибутив: ${distro.id}",
                        "Unknown distro: ${distro.id}",
                    )
                )
        }
    }

    private fun resolveLxcImageUrl(distroKey: String, release: String, lxc: String, en: Boolean): String {
        val index = fetchText("https://images.linuxcontainers.org/meta/1.0/index-system", en)
        val prefix = "$distroKey;$release;$lxc;default;"
        val line =
            index.lineSequence().lastOrNull { it.startsWith(prefix) }
                ?: index.lineSequence().lastOrNull { it.startsWith("$distroKey;") && it.contains(";$lxc;default;") }
                ?: error(
                    tr(
                        en,
                        "Образ $distroKey ($lxc) не найден в репозитории LXC",
                        "Image $distroKey ($lxc) not found in LXC repository",
                    )
                )
        val path = line.split(';').getOrNull(5)?.trim().orEmpty()
        check(path.startsWith("/")) {
            tr(
                en,
                "Некорректный путь образа LXC: $line",
                "Invalid LXC image path: $line",
            )
        }
        return "https://images.linuxcontainers.org${path}rootfs.tar.xz"
    }

    private fun urlReachable(url: String): Boolean =
        runCatching {
            val conn =
                (URL(url).openConnection() as HttpURLConnection).apply {
                    requestMethod = "HEAD"
                    connectTimeout = 8_000
                    readTimeout = 8_000
                    instanceFollowRedirects = true
                }
            try {
                conn.responseCode in 200..299
            } finally {
                conn.disconnect()
            }
        }.getOrDefault(false)

    private fun ensureProotCompat(dir: File, distro: LinuxDistro) {
        val stamp = File(dir, ".flashagent_compat_v3")
        if (stamp.isFile) return
        runCatching {
            configureRootfs(dir, distro)
            stamp.writeText("${distro.id}\n")
        }
    }

    private fun configureRootfs(dir: File, distro: LinuxDistro = activeDistro) {
        val etc = File(dir, "etc").apply { mkdirs() }
        File(etc, "resolv.conf").apply {
            if (isSymlink(this) || exists()) delete()
            writeText("nameserver 1.1.1.1\nnameserver 8.8.8.8\n")
        }
        File(etc, "hosts").apply {
            if (isSymlink(this)) delete()
            if (!exists()) writeText("127.0.0.1 localhost\n::1 localhost\n")
        }
        // Fix glibc DNS & NSS lookups: LXC systemd images default to `resolve [!UNAVAIL=return]`
        // which breaks DNS completely under proot because systemd-resolved is not running.
        val nsswitch = File(etc, "nsswitch.conf")
        if (nsswitch.exists() || distro.pkgMgr != "apk") {
            if (isSymlink(nsswitch)) nsswitch.delete()
            nsswitch.writeText(
                "passwd: files\n" +
                    "group: files\n" +
                    "shadow: files\n" +
                    "gshadow: files\n" +
                    "hosts: files dns\n" +
                    "networks: files\n" +
                    "protocols: files\n" +
                    "services: files\n" +
                    "ethers: files\n" +
                    "rpc: files\n"
            )
        }
        File(dir, "workspace").mkdirs()
        File(dir, "tmp").apply {
            mkdirs()
            runCatching { Os.chmod(absolutePath, 0x3ff) } // 01777
        }
        File(dir, "var/tmp").apply {
            mkdirs()
            runCatching { Os.chmod(absolutePath, 0x3ff) }
        }
        File(dir, "run").mkdirs()
        File(dir, "root").mkdirs()

        when (distro.pkgMgr) {
            "pacman" -> configurePacmanForProot(dir)
            "apt-get" -> configureAptForProot(dir)
            "dnf" -> configureDnfForProot(dir)
        }
    }

    private fun configurePacmanForProot(dir: File) {
        val pacmanConf = File(dir, "etc/pacman.conf")
        if (pacmanConf.isFile) {
            val raw = runCatching { pacmanConf.readText() }.getOrDefault("")
            if (raw.isNotEmpty()) {
                var hasDisableSandbox = false
                val updated =
                    raw.lines().map { line ->
                        val t = line.trim()
                        when {
                            t == "CheckSpace" -> "#CheckSpace"
                            t.startsWith("DownloadUser") -> "#$line"
                            t == "DisableSandbox" -> {
                                hasDisableSandbox = true
                                line
                            }
                            t.startsWith("SigLevel") -> "SigLevel = Never"
                            t.startsWith("LocalFileSigLevel") -> "LocalFileSigLevel = Never"
                            else -> line
                        }
                    }.toMutableList()
                if (!hasDisableSandbox) {
                    val optIdx = updated.indexOfFirst { it.trim() == "[options]" }
                    if (optIdx >= 0) updated.add(optIdx + 1, "DisableSandbox")
                    else updated.add(0, "DisableSandbox")
                }
                pacmanConf.writeText(updated.joinToString("\n") + "\n")
            }
        }
        val mirrorlist = File(dir, "etc/pacman.d/mirrorlist")
        if (mirrorlist.parentFile?.exists() == true || mirrorlist.parentFile?.mkdirs() == true) {
            val existing = runCatching { mirrorlist.readText() }.getOrDefault("")
            val hasBrokenHttpsGeo = existing.contains("https://mirror.archlinuxarm.org/")
            val hasServer = existing.lineSequence().any { it.trim().startsWith("Server") }
            if (!hasServer || hasBrokenHttpsGeo) {
                val content =
                    if (arch == "x86_64") {
                        "Server = https://geo.mirror.pkgbuild.com/\$repo/os/\$arch\n"
                    } else {
                        "Server = https://de3.mirror.archlinuxarm.org/\$arch/\$repo\n" +
                            "Server = http://mirror.archlinuxarm.org/\$arch/\$repo\n"
                    }
                mirrorlist.writeText(content)
            }
        }
        File(dir, "var/cache/pacman/pkg").mkdirs()
        File(dir, "var/lib/pacman/sync").mkdirs()
    }

    private fun configureAptForProot(dir: File) {
        val aptConfDir = File(dir, "etc/apt/apt.conf.d").apply { mkdirs() }
        File(aptConfDir, "99flashagent-proot").writeText(
            "APT::Sandbox::User \"root\";\n" +
                "APT::Install-Recommends \"false\";\n" +
                "DPkg::Options { \"--force-confdef\"; \"--force-confold\"; };\n"
        )
        val policyRc = File(dir, "usr/sbin/policy-rc.d")
        policyRc.parentFile?.mkdirs()
        policyRc.writeText("#!/bin/sh\nexit 101\n")
        runCatching { Os.chmod(policyRc.absolutePath, 0x1ed) } // 0755
        File(dir, "var/cache/apt/archives/partial").mkdirs()
        File(dir, "var/lib/apt/lists/partial").mkdirs()
    }

    private fun configureDnfForProot(dir: File) {
        val dnfConf = File(dir, "etc/dnf/dnf.conf")
        dnfConf.parentFile?.mkdirs()
        val existing = if (dnfConf.isFile) runCatching { dnfConf.readText() }.getOrDefault("") else "[main]\n"
        if (!existing.contains("install_weak_deps")) {
            dnfConf.writeText(existing.trimEnd() + "\ninstall_weak_deps=False\n")
        }
        File(dir, "var/cache/dnf").mkdirs()
        File(dir, "var/cache/libdnf5").mkdirs()
        File(dir, "var/lib/rpm").mkdirs()
    }

    private fun normalizeSingleTopDir(destDir: File) {
        if (File(destDir, "etc").isDirectory && (File(destDir, "usr").isDirectory || File(destDir, "bin").isDirectory)) {
            return
        }
        val children = destDir.listFiles()?.filter { it.isDirectory } ?: return
        if (children.size == 1) {
            val nested = children.first()
            if (File(nested, "etc").isDirectory || File(nested, "usr").isDirectory) {
                nested.listFiles()?.forEach { item ->
                    val target = File(destDir, item.name)
                    if (!target.exists()) item.renameTo(target)
                }
                nested.deleteRecursively()
            }
        }
    }

    suspend fun installPackages(
        packages: List<String>,
        distro: LinuxDistro = activeDistro,
        onStatus: (String) -> Unit,
    ): Result<String> =
        withContext(Dispatchers.IO) {
            runCatching {
                val en = appLanguageEnglish
                check(isInstalled(distro)) {
                    tr(en, "Сначала установи ${distro.name}", "Install ${distro.name} first")
                }
                val clean =
                    packages
                        .map { it.trim() }
                        .filter { it.matches(Regex("[a-zA-Z0-9._+-]+")) }
                check(clean.isNotEmpty()) {
                    tr(en, "Не указаны пакеты", "No packages specified")
                }
                onStatus(
                    tr(
                        en,
                        "Устанавливаю (${distro.pkgMgr}): ${clean.joinToString(", ")}…",
                        "Installing (${distro.pkgMgr}): ${clean.joinToString(", ")}…",
                    )
                )
                val res = exec(distro.installCommand(clean), distro = distro)
                if (res.exitCode != 0) {
                    error(
                        tr(
                            en,
                            "${distro.pkgMgr} завершился с кодом ${res.exitCode}:\n${res.output.takeLast(600)}",
                            "${distro.pkgMgr} exited with code ${res.exitCode}:\n${res.output.takeLast(600)}",
                        )
                    )
                }
                res.output.trim().takeLast(400)
            }
        }

    suspend fun remove(distro: LinuxDistro = activeDistro) =
        withContext(Dispatchers.IO) {
            rootfsFor(distro).deleteRecursively()
            if (distro.id == "alpine") {
                legacyRootfs.deleteRecursively()
                File(distrosDir, "alpine").deleteRecursively()
            }
            val remaining = installedDistros()
            if (activeDistro.id == distro.id) {
                if (remaining.isNotEmpty()) setActiveDistro(remaining.first())
                else activeFile.delete()
            }
        }

    data class ExecResult(val exitCode: Int, val output: String)

    data class PtyLaunchSpec(
        val executable: String,
        val cwd: String,
        val args: Array<String>,
        val env: Array<String>,
        val label: String,
    )

    fun buildInteractivePtySpec(
        distro: LinuxDistro? = activeDistro,
        workspace: File? = null,
    ): PtyLaunchSpec {
        val wsDir = workspace?.takeIf { it.isDirectory }
        if (distro != null && isInstalled(distro)) {
            tmpDir.mkdirs()
            val dir = rootfsFor(distro)
            ensureProotCompat(dir, distro)
            val argList =
                mutableListOf(
                    "proot",
                    "-0",
                    "--link2symlink",
                    "-r",
                    dir.absolutePath,
                    "-b",
                    "/dev",
                    "-b",
                    "/dev/urandom:/dev/random",
                    "-b",
                    "${tmpDir.absolutePath}:/dev/shm",
                    "-b",
                    "/proc",
                    "-b",
                    "/sys",
                )
            if (File("/storage/emulated/0").isDirectory) {
                argList += listOf("-b", "/storage/emulated/0:/sdcard")
            }
            if (wsDir != null) {
                argList += listOf("-b", "${wsDir.absolutePath}:/workspace", "-w", "/workspace")
            } else {
                argList += listOf("-w", "/root")
            }
            val safeTag = distro.id.replace(Regex("[^a-zA-Z0-9_-]"), "")
            val initScript =
                "unset LD_LIBRARY_PATH; " +
                    "export PS1='\\[\\e[38;5;244m\\]${safeTag}\\[\\e[0m\\] \\[\\e[1;37m\\]\\w\\[\\e[0m\\] \\$ '; " +
                    "if [ -x /bin/bash ]; then exec /bin/bash -i; " +
                    "elif [ -x /usr/bin/bash ]; then exec /usr/bin/bash -i; " +
                    "else exec /bin/sh -i; fi"
            argList += listOf("/bin/sh", "-c", initScript)

            val envList =
                arrayOf(
                    "LD_LIBRARY_PATH=${libDir.absolutePath}",
                    "PROOT_LOADER=${loaderBin.absolutePath}",
                    "PROOT_TMP_DIR=${tmpDir.absolutePath}",
                    "PROOT_NO_SECCOMP=1",
                    "HOME=/root",
                    "PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
                    "TERM=xterm-256color",
                    "COLORTERM=truecolor",
                    "LANG=C.UTF-8",
                    "DEBIAN_FRONTEND=noninteractive",
                )
            return PtyLaunchSpec(
                executable = prootBin.absolutePath,
                cwd = (wsDir ?: context.filesDir).absolutePath,
                args = argList.toTypedArray(),
                env = envList,
                label = distro.shortName,
            )
        }
        return PtyLaunchSpec(
            executable = "/system/bin/sh",
            cwd = (wsDir ?: context.filesDir).absolutePath,
            args = arrayOf("sh", "-i"),
            env =
                arrayOf(
                    "TERM=xterm-256color",
                    "HOME=${context.filesDir.absolutePath}",
                    "PATH=/system/bin:/system/xbin:/vendor/bin",
                ),
            label = "Android",
        )
    }

    private fun buildProotProcess(
        command: String,
        distro: LinuxDistro,
        workspace: File?,
    ): ProcessBuilder {
        tmpDir.mkdirs()
        val dir = rootfsFor(distro)
        ensureProotCompat(dir, distro)
        val args =
            mutableListOf(
                prootBin.absolutePath,
                "-0",
                "--link2symlink",
                "-r",
                dir.absolutePath,
                "-b",
                "/dev",
                "-b",
                "/dev/urandom:/dev/random",
                "-b",
                "${tmpDir.absolutePath}:/dev/shm",
                "-b",
                "/proc",
                "-b",
                "/sys",
            )
        if (File("/storage/emulated/0").isDirectory) {
            args += listOf("-b", "/storage/emulated/0:/sdcard")
        }
        if (workspace != null && workspace.isDirectory) {
            args += listOf("-b", "${workspace.absolutePath}:/workspace", "-w", "/workspace")
        } else {
            args += listOf("-w", "/root")
        }
        // Unset Android host LD_LIBRARY_PATH inside guest so Bionic libs never pollute glibc/musl tools.
        args += listOf("/bin/sh", "-c", "unset LD_LIBRARY_PATH; $command")

        return ProcessBuilder(args).redirectErrorStream(true).apply {
            environment().apply {
                put("LD_LIBRARY_PATH", libDir.absolutePath)
                put("PROOT_LOADER", loaderBin.absolutePath)
                put("PROOT_TMP_DIR", tmpDir.absolutePath)
                put("PROOT_NO_SECCOMP", "1")
                put("HOME", "/root")
                put("PATH", "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin")
                put("TERM", "xterm-256color")
                put("LANG", "C.UTF-8")
                put("DEBIAN_FRONTEND", "noninteractive")
            }
        }
    }

    fun exec(
        command: String,
        workspace: File? = null,
        distro: LinuxDistro = activeDistro,
    ): ExecResult {
        val proc = buildProotProcess(command, distro, workspace).start()
        val out = proc.inputStream.bufferedReader().use { it.readText() }
        val code = proc.waitFor()
        return ExecResult(code, out)
    }

    fun execAndroidSh(command: String, workspace: File? = null): ExecResult {
        val pb = ProcessBuilder("/system/bin/sh", "-c", command).redirectErrorStream(true)
        if (workspace != null && workspace.isDirectory) {
            pb.directory(workspace)
        }
        val proc = pb.start()
        val out = proc.inputStream.bufferedReader().use { it.readText() }
        val code = proc.waitFor()
        return ExecResult(code, out)
    }

    fun startStream(
        command: String,
        useLinux: Boolean,
        workspace: File? = null,
    ): Process {
        val current = activeDistro
        if (!useLinux || !isInstalled(current)) {
            val pb = ProcessBuilder("/system/bin/sh", "-c", command).redirectErrorStream(true)
            if (workspace != null && workspace.isDirectory) pb.directory(workspace)
            return pb.start()
        }
        return buildProotProcess(command, current, workspace).start()
    }

    private fun fetchText(url: String, en: Boolean): String {
        val conn =
            (URL(url).openConnection() as HttpURLConnection).apply {
                connectTimeout = 15_000
                readTimeout = 20_000
                instanceFollowRedirects = true
            }
        return try {
            check(conn.responseCode in 200..299) {
                tr(
                    en,
                    "HTTP ${conn.responseCode} при загрузке $url",
                    "HTTP ${conn.responseCode} fetching $url",
                )
            }
            conn.inputStream.bufferedReader().use { it.readText() }
        } finally {
            conn.disconnect()
        }
    }

    private fun downloadFile(url: String, dest: File, en: Boolean, onProgress: (Int) -> Unit = {}) {
        val conn =
            (URL(url).openConnection() as HttpURLConnection).apply {
                connectTimeout = 15_000
                readTimeout = 90_000
                instanceFollowRedirects = true
            }
        try {
            check(conn.responseCode in 200..299) {
                tr(
                    en,
                    "HTTP ${conn.responseCode} при загрузке $url",
                    "HTTP ${conn.responseCode} downloading $url",
                )
            }
            val total = conn.contentLengthLong
            var readTotal = 0L
            var lastPct = -1
            conn.inputStream.use { input ->
                FileOutputStream(dest).use { output ->
                    val buf = ByteArray(32 * 1024)
                    while (true) {
                        val n = input.read(buf)
                        if (n < 0) break
                        output.write(buf, 0, n)
                        readTotal += n
                        if (total > 0) {
                            val pct = ((readTotal * 100L) / total).toInt().coerceIn(0, 100)
                            if (pct != lastPct && pct % 2 == 0) {
                                lastPct = pct
                                onProgress(pct)
                            }
                        }
                    }
                }
            }
        } finally {
            conn.disconnect()
        }
    }

    private fun normalizeTarPath(raw: String): String? {
        val parts = raw.replace('\\', '/').split('/')
        val out = ArrayList<String>(parts.size)
        for (p in parts) {
            when (p) {
                "", "." -> continue
                ".." -> return null
                else -> out += p
            }
        }
        return if (out.isEmpty()) null else out.joinToString("/")
    }

    private fun isInsideRoot(rootCanonical: String, candidate: File): Boolean {
        val parent = candidate.parentFile?.canonicalFile ?: return false
        val rootPrefix = rootCanonical + File.separator
        if (parent.path != rootCanonical && !parent.path.startsWith(rootPrefix)) return false
        val resolved = File(parent, candidate.name)
        return resolved.path.startsWith(rootPrefix)
    }

    private fun parsePaxHeaders(data: ByteArray): Map<String, String> {
        val map = mutableMapOf<String, String>()
        var i = 0
        while (i < data.size) {
            val sp = data.indexOfByte(' '.code.toByte(), i)
            if (sp <= i) break
            val lenStr = String(data, i, sp - i, Charsets.US_ASCII)
            val len = lenStr.toIntOrNull() ?: break
            if (len <= 0 || i + len > data.size) break
            val recEnd = (i + len).let { if (it > sp + 1 && data[it - 1] == '\n'.code.toByte()) it - 1 else it }
            val record = String(data, sp + 1, recEnd - (sp + 1), Charsets.UTF_8)
            val eq = record.indexOf('=')
            if (eq > 0) {
                map[record.substring(0, eq)] = record.substring(eq + 1)
            }
            i += len
        }
        return map
    }

    private fun ByteArray.indexOfByte(target: Byte, fromIndex: Int): Int {
        for (i in fromIndex until size) {
            if (this[i] == target) return i
        }
        return -1
    }

    private fun relativeSymlinkTarget(fromFile: File, toFile: File): String {
        val fromDir = fromFile.parentFile?.canonicalFile ?: return toFile.name
        val toCanon = toFile.canonicalFile
        return runCatching { toCanon.relativeTo(fromDir).path }.getOrElse { toFile.name }
    }

    private fun extractTar(archive: File, destDir: File, isGzip: Boolean) {
        val rootCanonical = destDir.canonicalPath
        val raw = BufferedInputStream(FileInputStream(archive), 32 * 1024)
        val stream: InputStream = if (isGzip) GZIPInputStream(raw) else XZInputStream(raw)
        stream.use { tar ->
            val header = ByteArray(512)
            val buf = ByteArray(16 * 1024)
            var nextLongName: String? = null
            var nextLongLink: String? = null
            var nextPax: Map<String, String>? = null

            while (readFully(tar, header)) {
                if (header.all { it == 0.toByte() }) break
                val rawName = readTarString(header, 0, 100)
                val prefix = readTarString(header, 345, 155)
                val mode = parseOctal(header, 100, 8).toInt()
                val headerSize = parseOctal(header, 124, 12)
                val typeFlag = header[156].toInt().toChar()
                val rawLink = readTarString(header, 157, 100)

                if (typeFlag == 'L' || typeFlag == 'K') {
                    val data = readExactBytes(tar, headerSize)
                    skipPadding(tar, headerSize)
                    val str = String(data, Charsets.UTF_8).trimEnd('\u0000')
                    if (typeFlag == 'L') nextLongName = str else nextLongLink = str
                    continue
                }
                if (typeFlag == 'x') {
                    val data = readExactBytes(tar, headerSize)
                    skipPadding(tar, headerSize)
                    nextPax = parsePaxHeaders(data)
                    continue
                }
                if (typeFlag == 'g') {
                    skipFully(tar, headerSize)
                    skipPadding(tar, headerSize)
                    continue
                }

                val pax = nextPax
                nextPax = null
                val name =
                    pax?.get("path")
                        ?: nextLongName
                        ?: if (prefix.isNotEmpty()) "$prefix/$rawName" else rawName
                val link = pax?.get("linkpath") ?: nextLongLink ?: rawLink
                val size = pax?.get("size")?.toLongOrNull()?.takeIf { it >= 0L } ?: headerSize
                nextLongName = null
                nextLongLink = null

                val cleanName = normalizeTarPath(name)
                if (cleanName == null) {
                    skipFully(tar, size)
                    skipPadding(tar, size)
                    continue
                }
                val outFile = File(destDir, cleanName)
                val parent = outFile.parentFile
                if (parent == null) {
                    skipFully(tar, size)
                    skipPadding(tar, size)
                    continue
                }
                // Lexical TarSlip guard: normalizeTarPath already rejected `..`, and verifying
                // against rootCanonical without resolving target symlinks keeps merged-/usr and
                // absolute rootfs symlinks (Arch/Debian/Ubuntu/Fedora) intact.
                val rootPrefix = rootCanonical + File.separator
                val lexicalPath = File(rootCanonical, cleanName).toPath().normalize().toString()
                if (!lexicalPath.startsWith(rootPrefix)) {
                    skipFully(tar, size)
                    skipPadding(tar, size)
                    continue
                }

                when (typeFlag) {
                    '5' -> {
                        if (isInsideRoot(rootCanonical, outFile)) {
                            outFile.mkdirs()
                            runCatching { Os.chmod(outFile.absolutePath, (mode and 0x1ff) or 0x1c0) }
                        }
                    }
                    '2' -> {
                        if (!parent.exists()) parent.mkdirs()
                        if (isInsideRoot(rootCanonical, outFile)) {
                            if (outFile.exists() || isSymlink(outFile)) outFile.delete()
                            runCatching { Os.symlink(link, outFile.absolutePath) }
                        }
                    }
                    '1' -> {
                        val cleanLink = normalizeTarPath(link)
                        if (cleanLink != null) {
                            if (!parent.exists()) parent.mkdirs()
                            val target = File(destDir, cleanLink)
                            if (isInsideRoot(rootCanonical, outFile) && isInsideRoot(rootCanonical, target)) {
                                if (outFile.exists() || isSymlink(outFile)) outFile.delete()
                                runCatching { Os.link(target.absolutePath, outFile.absolutePath) }
                                    .onFailure {
                                        if (target.isFile) {
                                            runCatching {
                                                val targetMode =
                                                    runCatching { Os.lstat(target.absolutePath).st_mode and 0x1ff }
                                                        .getOrDefault(mode and 0x1ff)
                                                target.copyTo(outFile, overwrite = true)
                                                Os.chmod(outFile.absolutePath, targetMode or 0x180)
                                            }
                                        } else {
                                            val rel = relativeSymlinkTarget(outFile, target)
                                            runCatching { Os.symlink(rel, outFile.absolutePath) }
                                        }
                                    }
                            }
                        }
                    }
                    '0',
                    '\u0000' -> {
                        if (!parent.exists()) parent.mkdirs()
                        if (isInsideRoot(rootCanonical, outFile)) {
                            if (outFile.exists() || isSymlink(outFile)) outFile.delete()
                            FileOutputStream(outFile).use { fos ->
                                var remaining = size
                                while (remaining > 0) {
                                    val toRead = minOf(remaining, buf.size.toLong()).toInt()
                                    val n = tar.read(buf, 0, toRead)
                                    if (n < 0) throw EOFException("Unexpected EOF while extracting $cleanName")
                                    fos.write(buf, 0, n)
                                    remaining -= n
                                }
                            }
                            runCatching { Os.chmod(outFile.absolutePath, (mode and 0x1ff) or 0x180) }
                        } else {
                            skipFully(tar, size)
                        }
                    }
                    else -> skipFully(tar, size)
                }
                skipPadding(tar, size)
            }
        }
    }

    private fun isSymlink(file: File): Boolean =
        runCatching { Os.lstat(file.absolutePath); true }.getOrDefault(false)

    private fun readFully(input: InputStream, buf: ByteArray): Boolean {
        var off = 0
        while (off < buf.size) {
            val n = input.read(buf, off, buf.size - off)
            if (n < 0) {
                if (off == 0) return false
                throw EOFException("Unexpected EOF reading tar header")
            }
            off += n
        }
        return true
    }

    private fun readExactBytes(input: InputStream, size: Long): ByteArray {
        require(size in 0L..MAX_TAR_HEADER_BYTES) { "Tar header entry too large: $size" }
        val out = ByteArray(size.toInt())
        var off = 0
        while (off < out.size) {
            val n = input.read(out, off, out.size - off)
            if (n < 0) throw EOFException("Unexpected EOF reading tar metadata")
            off += n
        }
        return out
    }

    private fun skipFully(input: InputStream, count: Long) {
        var rem = count
        val scratch = ByteArray(4096)
        while (rem > 0) {
            val n = input.read(scratch, 0, minOf(rem, scratch.size.toLong()).toInt())
            if (n < 0) throw EOFException("Unexpected EOF skipping tar entry")
            rem -= n
        }
    }

    private companion object {
        const val MAX_TAR_HEADER_BYTES = 1024L * 1024L
    }

    private fun skipPadding(input: InputStream, size: Long) {
        val rem = (size % 512L).toInt()
        if (rem != 0) skipFully(input, (512 - rem).toLong())
    }

    private fun readTarString(buf: ByteArray, offset: Int, length: Int): String {
        var end = offset
        val max = offset + length
        while (end < max && buf[end] != 0.toByte()) end++
        return String(buf, offset, end - offset, Charsets.UTF_8)
    }

    private fun parseOctal(buf: ByteArray, offset: Int, length: Int): Long {
        var result = 0L
        val end = offset + length
        for (i in offset until end) {
            val b = buf[i].toInt()
            if (b == 0 || b == ' '.code) {
                if (result != 0L) break else continue
            }
            if (b in '0'.code..'7'.code) {
                result = (result shl 3) or (b - '0'.code).toLong()
            }
        }
        return result
    }
}
