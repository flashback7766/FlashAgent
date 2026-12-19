package dev.flashagent.mobile

import java.io.*

// The on-disk format uses explicit field order and enum names, independent of R8.
internal object ChatCodec {
    data class Index(
        val selected: String,
        val history: List<String>,
        val phone: Connection?,
        val workspacePath: String = "",
    )

    private fun pack(encode: DataOutputStream.() -> Unit): ByteArray {
        val buffer = ByteArrayOutputStream()
        DataOutputStream(buffer).use {
            it.writeInt(9)
            it.encode()
        }
        return buffer.toByteArray()
    }

    private fun <T> unpack(bytes: ByteArray, decode: DataInputStream.(Int) -> T): T =
        DataInputStream(ByteArrayInputStream(bytes)).use {
            val version = it.readInt()
            require(version in 5..9)
            it.decode(version).also { _ -> require(it.available() == 0) }
        }

    private fun DataOutputStream.str(s: String?) {
        if (s == null) {
            writeInt(-1)
            return
        }
        val bytes = s.toByteArray()
        writeInt(bytes.size)
        write(bytes)
    }

    private fun DataInputStream.optional(): String? {
        val n = readInt()
        if (n == -1) return null
        require(n in 0..available())
        return ByteArray(n).also { readFully(it) }.decodeToString()
    }

    private fun DataInputStream.str() = requireNotNull(optional())

    private fun DataInputStream.count() = readInt().also { require(it in 0..available()) }

    private fun DataOutputStream.connection(c: Connection?) {
        str(c?.model)
        if (c != null) {
            str(c.provider)
            str(c.url)
            str(c.key)
            str(c.protocol)
            str(c.userAgent)
        }
    }

    private fun DataInputStream.connection(): Connection? {
        val model = optional() ?: return null
        return Connection(Engine.Phone, model, str(), str(), str(), str(), str())
    }

    fun index(value: Index) = pack {
        str(value.selected)
        writeInt(value.history.size)
        value.history.forEach { str(it) }
        connection(value.phone)
        str(value.workspacePath)
    }

    fun index(bytes: ByteArray) =
        unpack(bytes) {
            Index(str(), List(count()) { str() }, connection(), str())
        }

    private fun DataOutputStream.turn(t: Turn) {
        str(t.id)
        str(t.prompt)
        str(t.file)
        str(t.model)
        str(t.mode.name)
        str(t.image)
        str(t.document)
        str(if (t.busy) Stage.Stopped.name else t.stage.name)
        str(t.text)
        str(t.failure)
        writeBoolean(t.photoOnly)
        writeLong(t.inputTokens)
        writeLong(t.outputTokens)
        writeLong(t.cachedTokens)
        writeLong(t.durationMs)
        writeLong(t.lastPromptTokens)
        writeLong(t.lastOutputTokens)
        str(t.activeRole)
        writeInt(t.step)
        writeInt(t.children.size)
        for (a in t.children.values) {
            str(a.id)
            str(a.role)
            str(a.task)
            str(a.state)
            str(a.answer)
        }
        val starts =
            java.util.Collections.newSetFromMap(java.util.IdentityHashMap<AgentAction, Boolean>()).apply {
                t.feed.filterIsInstance<Inspections>().forEach { grp ->
                    grp.items.firstOrNull()?.let { add(it) }
                }
            }
        val parts = t.feed.flatMap { if (it is Inspections) it.items else listOf(it) }
        writeInt(parts.size)
        for (part in parts) when (part) {
            is Direction -> {
                writeByte(4)
                str(part.text)
            }
            is Passage -> {
                writeByte(1)
                str(part.value)
            }
            is ReasoningBlock -> {
                writeByte(2)
                str(part.value)
                writeLong(part.startedAtMs)
                writeLong(part.finishedAtMs)
            }
            is AgentAction -> {
                writeByte(if (part in starts) 5 else 3)
                writeLong(part.id)
                str(part.tool)
                str(part.details)
                str(part.cwd)
                str(part.caption)
                str(part.diff)
                str(part.output)
                writeBoolean(part.failed)
                writeBoolean(part.unchanged)
                writeBoolean(part.declined)
                writeLong(part.startedAtMs)
                writeLong(part.finishedAtMs)
            }
            is RoleTransition -> {
                writeByte(6)
                str(part.role)
                str(part.model)
                str(part.effort)
            }
            is Inspections -> error("Nested tool group")
        }
    }

    private fun DataInputStream.turn(version: Int): Turn {
        val id = str()
        val t = Turn(str(), optional(), str(), Mode.valueOf(str()), optional(), optional(), id)
        val stage = Stage.valueOf(str())
        val text = str()
        t.failure = optional()
        t.photoOnly = readBoolean()
        if (version >= 2) {
            t.inputTokens = readLong()
            t.outputTokens = readLong()
            t.cachedTokens = readLong()
            if (version >= 6) t.durationMs = readLong()
            if (version >= 8) {
                t.lastPromptTokens = readLong()
                t.lastOutputTokens = readLong()
                t.activeRole = str()
            }
            t.step = readInt()
        }
        if (version >= 4)
            repeat(count()) { t.receive(AgentEvent.Child(str(), str(), str(), str(), str())) }
        repeat(count()) {
            when (val tag = readByte().toInt()) {
                4 -> t.feed.add(Direction(str()))
                6 -> t.feed.add(RoleTransition(str(), str(), str()))
                1 -> t.feed.add(Passage().apply { value = str() })
                2 -> {
                    val value = str()
                    val started = if (version >= 9) readLong() else 0L
                    val finished = if (version >= 9) readLong() else 0L
                    t.feed.add(
                        ReasoningBlock(started).apply {
                            this.value = value
                            this.finishedAtMs = finished
                        }
                    )
                }
                3,
                5 -> {
                    val actionId = readLong()
                    val tool = str()
                    val details = str()
                    val cwd = str()
                    val caption = if (version >= 2) str() else ""
                    val diff = str()
                    val output = optional()
                    val failed = readBoolean()
                    val unchanged = readBoolean()
                    val declined = readBoolean()
                    val started = if (version >= 9) readLong() else 0L
                    val finished = if (version >= 9) readLong() else 0L
                    val action =
                        AgentAction(actionId, tool, details, cwd, startedAtMs = started).apply {
                            this.caption = caption
                            this.diff = diff
                            this.output = output
                            this.failed = failed
                            this.unchanged = unchanged
                            this.declined = declined
                            this.finishedAtMs = finished
                        }
                    t.actions.add(action)
                    if (
                        tool == "edit" ||
                            tool == "run_shell" ||
                            tool == "android_sh" ||
                            tool == "spawn_agent" ||
                            tool == "delegate_execution" ||
                            tool == "escalate_to_planner"
                    ) {
                        t.feed.add(action)
                    } else {
                        val group =
                            (t.feed.lastOrNull() as? Inspections)?.takeIf { tag != 5 }
                                ?: Inspections(started).also { t.feed.add(it) }
                        group.items.add(action)
                        if (finished > group.finishedAtMs) group.finishedAtMs = finished
                    }
                }
                else -> error("Unknown chat entry")
            }
        }
        t.text = text
        t.stage = stage
        return t
    }

    fun chat(c: Chat) = pack {
        val p = c.project
        str(c.session)
        str(p.name)
        str(p.path)
        connection(p.connection)
        str(c.permission.name)
        str(c.effort)
        str(c.goal)
        writeFloat(c.temperature ?: -1f)
        writeBoolean(c.delegate)
        writeBoolean(c.verbose)
        str(
            c.turns.lastOrNull()?.queued?.let { if (c.draft.isEmpty()) it else "$it\n${c.draft}" }
                ?: c.draft
        )
        str(c.image)
        str(c.attachment)
        str(c.document)
        writeBoolean(c.pinned)
        str(c.customTitle)
        writeInt(c.turns.size)
        for (t in c.turns) {
            val variants = t.variants.ifEmpty { listOf(t) }
            writeInt(variants.indexOf(t).coerceAtLeast(0))
            writeInt(variants.size)
            variants.forEach { turn(it) }
        }
        val doneCompactions = c.compactions.filter { it.state == CompactionState.Done }
        writeInt(doneCompactions.size)
        for (comp in doneCompactions) {
            str(comp.afterTurnId)
            str(comp.focus)
            str(comp.summary)
            writeLong(comp.windowBefore)
            writeLong(comp.windowAfter)
            writeLong(comp.inputTokens)
            writeLong(comp.outputTokens)
        }
    }

    fun chat(bytes: ByteArray) =
        unpack(bytes) { version ->
            val session = str()
            val project = Project(str(), str(), connection())
            val c = Chat(project, session)
            c.permission = Mode.valueOf(str())
            c.effort = str()
            c.goal = str()
            c.temperature = readFloat().takeIf { it >= 0 }
            c.delegate = readBoolean()
            c.verbose = readBoolean()
            c.draft = str()
            c.image = optional()
            c.attachment = optional()
            c.document = optional()
            if (version >= 6) {
                c.pinned = readBoolean()
                c.customTitle = str()
            }
            repeat(count()) {
                val selected = readInt()
                val variants = List(count()) { turn(version) }
                if (variants.isNotEmpty()) {
                    if (variants.size > 1) variants.forEach { it.variants = variants }
                    c.turns.add(variants[selected.coerceIn(variants.indices)])
                }
            }
            if (version >= 7) {
                repeat(count()) {
                    val rec =
                        CompactionRecord(
                            afterTurnId = str(),
                            focus = str(),
                        ).apply {
                            summary = str()
                            windowBefore = readLong()
                            windowAfter = readLong()
                            inputTokens = readLong()
                            outputTokens = readLong()
                            state = CompactionState.Done
                        }
                    c.compactions.add(rec)
                }
            }
            c
        }
}
