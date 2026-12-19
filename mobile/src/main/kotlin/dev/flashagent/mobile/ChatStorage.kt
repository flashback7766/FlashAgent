package dev.flashagent.mobile

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.AtomicFile
import android.widget.Toast
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.snapshots.Snapshot
import java.io.File
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.conflate

internal class ChatStorage(private val context: Context) {
    private val dir = File(context.noBackupFilesDir, "conversations")
    private val key by lazy {
        val alias = "flashagent.chats.v1"
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        store.getKey(alias, null) as? SecretKey
            ?: run {
                check(!File(dir, "index").exists() && !File(dir, "index.bak").exists())
                KeyGenerator.getInstance("AES", "AndroidKeyStore")
                    .apply {
                        init(
                            KeyGenParameterSpec.Builder(
                                    alias,
                                    KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
                                )
                                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                                .setKeySize(256)
                                .build()
                        )
                    }
                    .generateKey()
            }
    }

    private fun file(name: String): AtomicFile {
        require(name == "index" || name.matches(Regex("fa-[0-9a-f-]{36}")))
        return AtomicFile(File(dir, name))
    }

    private fun read(name: String): ByteArray {
        val bytes = file(name).readFully()
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(128, bytes, 0, 12))
        cipher.updateAAD(name.toByteArray())
        return cipher.doFinal(bytes, 12, bytes.size - 12)
    }

    private fun write(name: String, bytes: ByteArray) {
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, key)
        cipher.updateAAD(name.toByteArray())
        val encrypted = cipher.doFinal(bytes)
        val target = file(name)
        val out = target.startWrite()
        try {
            out.write(cipher.iv)
            out.write(encrypted)
            target.finishWrite(out)
        } catch (e: Exception) {
            target.failWrite(out)
            throw e
        }
    }

    // Observe lightweight change markers. Only re-encode chats whose state changed.
    private fun stamp(chat: Chat): List<Any?> {
        val turn = chat.turns.lastOrNull()
        val last = turn?.actions?.lastOrNull()
        return listOf(
            chat.project.path,
            chat.project.connection?.model,
            chat.permission,
            chat.effort,
            chat.goal,
            chat.temperature,
            chat.delegate,
            chat.verbose,
            chat.pinned,
            chat.customTitle,
            chat.compactions.size,
            chat.compactions.lastOrNull()?.let {
                listOf(
                    it.afterTurnId,
                    it.state,
                    it.summary.length,
                    it.windowBefore,
                    it.windowAfter,
                    it.inputTokens,
                    it.outputTokens,
                )
            },
            chat.turns.size,
            turn?.queued,
            turn?.step,
            turn?.children?.toMap(),
            turn?.inputTokens,
            turn?.outputTokens,
            turn?.cachedTokens,
            turn?.lastPromptTokens,
            turn?.lastOutputTokens,
            turn?.activeRole,
            turn?.durationMs,
            chat.draft,
            chat.image,
            chat.attachment,
            chat.document,
            turn,
            turn?.stage,
            turn?.text?.length,
            turn?.failure,
            turn?.feed?.size,
            (turn?.feed?.lastOrNull() as? ReasoningBlock)?.value?.length,
            last,
            last?.diff,
            last?.output,
            last?.declined,
            last?.failed,
            last?.unchanged,
            last?.caption,
            turn?.variants?.size,
        )
    }

    private fun chats(vm: Demo) = (vm.history.toList() + vm.chat).distinct()

    private fun index(vm: Demo) =
        ChatCodec.Index(vm.chat.session, vm.history.map { it.session }, vm.savedPhone, vm.workspacePath)

    private val ioLock = Any()
    @Volatile private var storageLocked = false
    private var prior: ChatCodec.Index? = null
    private val saved = mutableMapOf<String, List<Any?>>()

    private data class RestoreResult(
        val workspacePath: String? = null,
        val hasPhone: Boolean = false,
        val phone: Connection? = null,
        val history: List<Chat> = emptyList(),
        val selected: Chat? = null,
        val locked: Boolean = false,
    )

    private fun hasExistingIndex() = File(dir, "index").exists() || File(dir, "index.bak").exists()

    fun flushNow(vm: Demo) {
        if (storageLocked) return
        synchronized(ioLock) {
            if (storageLocked) return
            save(vm)
        }
    }

    private fun save(vm: Demo) {
        if (storageLocked) return
        val snapshot = Snapshot.takeSnapshot()
        try {
            snapshot.enter {
                val next = index(vm)
                for (c in chats(vm)) {
                    val mark = stamp(c)
                    if (saved[c.session] != mark) {
                        write(c.session, ChatCodec.chat(c))
                        saved[c.session] = mark
                    }
                }
                if (next != prior) {
                    write("index", ChatCodec.index(next))
                    prior = next
                    val live = next.history.toSet() + next.selected
                    for (id in saved.keys.toList()) if (id !in live) {
                        file(id).delete()
                        saved.remove(id)
                    }
                }
            }
        } finally {
            snapshot.dispose()
        }
    }

    private fun restoreLocal(): RestoreResult {
        val indexExists = hasExistingIndex()
        val record =
            if (indexExists) runCatching { ChatCodec.index(read("index")) }.getOrNull()
            else null
        if (record == null) {
            // Recover orphaned encrypted conversation files instead of wiping the folder.
            val orphans =
                dir.listFiles()
                    ?.map { it.name }
                    ?.filter { it.matches(Regex("fa-[0-9a-f-]{36}")) }
                    ?.distinct()
                    .orEmpty()
            if (orphans.isEmpty()) return RestoreResult(locked = indexExists)
            val recovered =
                orphans.mapNotNull { id ->
                    runCatching {
                        ChatCodec.chat(read(id)).also {
                            check(it.session == id)
                            saved[id] = stamp(it)
                        }
                    }.getOrNull()
                }
            if (recovered.isEmpty()) return RestoreResult(locked = indexExists)
            return RestoreResult(
                history = recovered,
                selected = recovered.first(),
                locked = false,
            )
        }
        val all = linkedMapOf<String, Chat>()
        val distinctIds = (record.history + record.selected).distinct()
        for (id in distinctIds) {
            val loaded =
                runCatching {
                    ChatCodec.chat(read(id)).also {
                        check(it.session == id)
                        saved[id] = stamp(it)
                    }
                }.getOrNull()
            if (loaded != null) all[id] = loaded
        }
        val validHistory = record.history.mapNotNull { all[it] }
        val selected = all[record.selected] ?: validHistory.firstOrNull()
        prior =
            if (selected != null && all.size == distinctIds.size) record
            else null
        return RestoreResult(
            workspacePath = record.workspacePath.takeIf { it.isNotBlank() },
            hasPhone = true,
            phone = record.phone,
            history = validHistory,
            selected = selected,
            locked = false,
        )
    }

    suspend fun run(vm: Demo, onRestored: (() -> Unit)? = null) {
        var notified = false
        try {
            val outcome =
                withContext(Dispatchers.IO) {
                    synchronized(ioLock) {
                        runCatching { restoreLocal() }
                    }
                }
            val data = outcome.getOrNull()
            if (outcome.isFailure) {
                if (hasExistingIndex()) storageLocked = true
                withContext(Dispatchers.Main) {
                    vm.ready = true
                    notified = true
                    onRestored?.invoke()
                    val en = resolveEnglish(vm.languageMode)
                    Toast.makeText(
                            context,
                            tr(
                                en,
                                "Хранилище чатов недоступно. Изменения не сохраняются.",
                                "Chat storage is unavailable. Changes will not be saved.",
                            ),
                            Toast.LENGTH_LONG,
                        )
                        .show()
                }
                return
            }
            if (data != null && data.locked) {
                storageLocked = true
                withContext(Dispatchers.Main) {
                    vm.ready = true
                    notified = true
                    onRestored?.invoke()
                    val en = resolveEnglish(vm.languageMode)
                    Toast.makeText(
                            context,
                            tr(
                                en,
                                "Не удалось расшифровать сохранённые чаты. Запись приостановлена, чтобы не потерять данные.",
                                "Could not decrypt saved chats. Saving is paused to avoid overwriting existing data.",
                            ),
                            Toast.LENGTH_LONG,
                        )
                        .show()
                }
                return
            }
            withContext(Dispatchers.Main) {
                if (data != null) {
                    if (!data.workspacePath.isNullOrBlank()) vm.workspacePath = data.workspacePath
                    if (data.hasPhone) vm.savedPhone = data.phone
                    if (data.history.isNotEmpty()) {
                        val existing = vm.history.map { it.session }.toSet()
                        vm.history.addAll(data.history.filter { it.session !in existing })
                    }
                    if (data.selected != null) vm.chat = data.selected
                }
                vm.ready = true
                notified = true
                onRestored?.invoke()
            }
            withContext(Dispatchers.IO) {
                snapshotFlow { index(vm) to chats(vm).map { stamp(it) } }
                    .conflate()
                    .collect {
                        synchronized(ioLock) { save(vm) }
                        delay(160)
                    }
            }
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            if (hasExistingIndex()) storageLocked = true
            withContext(Dispatchers.Main) {
                vm.ready = true
                if (!notified) {
                    notified = true
                    onRestored?.invoke()
                }
                val en = resolveEnglish(vm.languageMode)
                Toast.makeText(
                        context,
                        tr(
                            en,
                            "Хранилище чатов недоступно. Изменения не сохраняются.",
                            "Chat storage is unavailable. Changes will not be saved.",
                        ),
                        Toast.LENGTH_LONG,
                    )
                    .show()
            }
        }
    }
}
