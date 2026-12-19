package dev.flashagent.mobile

import org.junit.Assert.*
import org.junit.Test

class StorageTest {
    @Test
    fun tuiEventsSurviveRestart() {
        val c = Chat(Project("my-app", "/sdcard/Projects/my-app"))
        c.effort = "high"
        c.draft = "draft\n"
        c.pinned = true
        c.customTitle = "Важная ветка"
        c.turns.add(
            Turn("hello", null, "m", Mode.Manual).apply {
                receive(AgentEvent.Caption("b", "2", false))
                receive(AgentEvent.Caption("a", "1", false))
                receive(AgentEvent.Start(1, "read", "a", "cwd", "1"))
                receive(AgentEvent.Start(2, "read", "b", "cwd", "2"))
                queued = "extra"
                receive(AgentEvent.Steered("extra"))
                receive(AgentEvent.Step(2))
                receive(AgentEvent.RoleSwitch("planner", "OpenCode", "deepseek-v4.1-flash", "high"))
                receive(AgentEvent.Usage(123, 45, 40))
                receive(AgentEvent.RoleSwitch("executor", "OpenCode", "qwen3.6", "low"))
                receive(AgentEvent.Usage(500, 80, 100))
                receive(AgentEvent.Usage(999, 120, 200, role = "subagent"))
                durationMs = 2450L
            }
        )
        c.compactions.add(
            CompactionRecord(c.turns.single().id, "keep schemas").apply {
                state = CompactionState.Done
                summary = "## Objective\nDone"
                windowBefore = 42_000L
                windowAfter = 3_100L
                inputTokens = 40_000L
                outputTokens = 420L
            }
        )
        val restored = ChatCodec.chat(ChatCodec.chat(c))
        assertEquals(c.draft, restored.draft)
        assertEquals("high", restored.effort)
        assertTrue(restored.pinned)
        assertEquals("Важная ветка", restored.customTitle)
        assertEquals("Важная ветка", restored.displayTitle)
        assertEquals("/sdcard/Projects/my-app", restored.project.path)
        val comp = restored.compactions.single()
        assertEquals(CompactionState.Done, comp.state)
        assertEquals("keep schemas", comp.focus)
        assertEquals(42_000L, comp.windowBefore)
        assertEquals(3_100L, comp.windowAfter)
        val turn = restored.turns.single()
        assertEquals(2, turn.step)
        assertEquals(1622L, turn.inputTokens)
        assertEquals(245L, turn.outputTokens)
        assertEquals(340L, turn.cachedTokens)
        assertEquals(123L, turn.lastPromptTokens)
        assertEquals(45L, turn.lastOutputTokens)
        assertEquals("executor", turn.activeRole)
        assertEquals(2450L, turn.durationMs)
        assertEquals(2, turn.feed.filterIsInstance<RoleTransition>().size)
        assertEquals("hello\nextra", turn.historyPrompt)
        assertEquals(listOf("a", "b"), turn.actions.map { it.caption })
        assertEquals(2, turn.feed.filterIsInstance<Inspections>().size)
        assertTrue(turn.actions.all { it.startedAtMs > 0L })
    }

    @Test
    fun selectedAnswerDraftAndLargeOutputRoundTrip() {
        val conn =
            Connection(
                Engine.Phone,
                "deepseek-v4.1-flash",
                "OpenCode Go",
                "https://opencode.ai/inference/go/v1",
                "sample",
                "openai",
            )
        val chat = Chat(Project("default", "/data/workspaces/default", connection = conn))
        chat.permission = Mode.AcceptAll
        chat.draft = "Следующее"
        chat.attachment = "sample"
        chat.image = "content://photo"
        val choices =
            List(2) { n ->
                Turn("вопрос", null, "deepseek-v4.1-flash", Mode.Manual).apply {
                    receive(AgentEvent.Reasoning("thinking"))
                    receive(AgentEvent.Start(1, "read", "details", "cwd"))
                    receive(AgentEvent.End(1, false, "д".repeat(70000)))
                    receive(AgentEvent.Text("Ответ $n"))
                    stage = Stage.Done
                }
            }
        choices.forEach { it.variants = choices }
        chat.turns.add(choices.first())
        val loaded = ChatCodec.chat(ChatCodec.chat(chat))
        assertEquals(chat.session, loaded.session)
        assertEquals(chat.permission, loaded.permission)
        assertEquals("Следующее", loaded.draft)
        assertEquals(chat.image, loaded.image)
        assertEquals("openai", loaded.project.connection!!.protocol)
        val turn = loaded.turns.single()
        assertSame(turn, turn.variants.first())
        assertEquals("Ответ 1", turn.variants.last().text)
        assertEquals(70000, turn.actions.single().output!!.length)
        assertTrue(turn.feed.first() is ReasoningBlock)
        val idx = ChatCodec.Index(chat.session, listOf(chat.session), conn, "/sdcard/Projects")
        val idxLoaded = ChatCodec.index(ChatCodec.index(idx))
        assertEquals(conn.url, idxLoaded.phone!!.url)
        assertEquals("/sdcard/Projects", idxLoaded.workspacePath)
    }

    @Test
    fun noApprovalNonceSurvivesAndBusyTurnBecomesStopped() {
        val c =
            Chat(
                Project(
                    "proj",
                    "/sdcard/proj",
                    connection = Connection(Engine.Phone, "qwen3.6", "Ollama", "http://192.168.1.5:11434", protocol = "ollama"),
                )
            )
        c.turns.add(
            Turn("edit", null, "qwen3.6", Mode.Manual).apply {
                receive(AgentEvent.Start(1, "edit", "x", "cwd"))
                receive(AgentEvent.Review(1, "nonce-secret", "+test"))
            }
        )
        val raw = ChatCodec.chat(c)
        assertFalse(raw.decodeToString().contains("nonce-secret"))
        val loaded = ChatCodec.chat(raw)
        assertEquals("ollama", loaded.project.connection!!.protocol)
        assertEquals(Stage.Stopped, loaded.turns.single().stage)
        assertNull(loaded.turns.single().actions.single().token)
        assertTrue(runCatching { ChatCodec.chat(raw.copyOf(30)) }.isFailure)
    }
}
