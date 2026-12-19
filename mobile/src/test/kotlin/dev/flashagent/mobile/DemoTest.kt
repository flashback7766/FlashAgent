package dev.flashagent.mobile

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.*
import org.junit.Before
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class DemoTest {
    private val dispatcher = StandardTestDispatcher()

    @Before
    fun setUp() {
        Dispatchers.setMain(dispatcher)
    }

    @After
    fun tearDown() {
        Dispatchers.resetMain()
    }

    private fun testVm(client: AgentClient): Demo {
        val vm = Demo()
        vm.client = client
        val conn =
            Connection(
                Engine.Phone,
                "deepseek-v4.1-flash",
                "OpenCode Go",
                "https://opencode.ai/inference/go/v1",
                protocol = "openai",
            )
        vm.savedPhone = conn
        vm.chat = Chat(Project("default", "/tmp/test-ws", conn))
        return vm
    }

    @Test
    fun streamsReasoningToolsAndTextInOrder() = runTest {
        val vm =
            testVm(
                object : AgentClient {
                    override fun stream(connection: Connection, request: AgentRequest) = flow {
                        emit(AgentEvent.Reasoning("Проверяю файл"))
                        emit(AgentEvent.Start(1, "read", "README.md", "/workspace"))
                        emit(AgentEvent.End(1, false, "# FlashAgent"))
                        emit(AgentEvent.Text("Готово!"))
                    }
                }
            )
        vm.send("Что в README?")
        advanceUntilIdle()
        val turn = vm.chat.turns.single()
        assertEquals(Stage.Done, turn.stage)
        assertEquals("Готово!", turn.text)
        assertEquals(3, turn.feed.size)
        assertTrue(turn.feed[0] is ReasoningBlock)
        assertTrue(turn.feed[1] is Inspections)
        assertTrue(turn.feed[2] is Passage)
    }

    @Test
    fun retryCreatesSwitchableVariantsUnderOnePrompt() = runTest {
        var count = 0
        val vm =
            testVm(
                object : AgentClient {
                    override fun stream(connection: Connection, request: AgentRequest) = flow {
                        count++
                        emit(AgentEvent.Text("Вариант $count"))
                    }
                }
            )
        vm.send("Привет")
        advanceUntilIdle()
        vm.retry(vm.chat.turns.single())
        advanceUntilIdle()
        assertEquals(1, vm.chat.turns.size)
        val current = vm.chat.turns.single()
        assertEquals("Вариант 2", current.text)
        assertEquals(2, current.variants.size)
        vm.selectVariant(current, 0)
        assertEquals("Вариант 1", vm.chat.turns.single().text)
    }

    @Test
    fun approvalAnswerIsSentOnceAndClearsToken() = runTest {
        var received: ReviewAnswer? = null
        val vm =
            testVm(
                object : AgentClient {
                    override fun stream(connection: Connection, request: AgentRequest) = flow {
                        emit(AgentEvent.Start(1, "run_shell", "echo hi", "/workspace"))
                        emit(AgentEvent.Review(1, "tok-1", ""))
                        received = request.answers.receive()
                        emit(AgentEvent.End(1, false, "hi"))
                        emit(AgentEvent.Text("Выполнено"))
                    }
                }
            )
        vm.send("Запусти echo hi")
        advanceUntilIdle()
        val turn = vm.chat.turns.single()
        assertEquals(Stage.Approval, turn.stage)
        val action = turn.actions.single()
        vm.answer(turn, action, allow = true)
        advanceUntilIdle()
        assertEquals("tok-1", received?.token)
        assertEquals(true, received?.allow)
        assertEquals(Stage.Done, turn.stage)
    }

    @Test
    fun applyConfigUpdatesConnectionWithoutDroppingActiveChat() {
        val vm = Demo()
        val cfg =
            AppConfigState(
                setupCompleted = true,
                activeProvider = "Ollama",
                activeModel = "qwen3.6",
                activeUrl = "http://192.168.1.10:11434",
                activeProtocol = "ollama",
                effort = "high",
                safeMode = false,
                yoloEnabled = true,
                temperature = 0.2f,
                providers = emptyList(),
            )
        vm.applyConfig(cfg)
        assertFalse(vm.setupRequired)
        assertEquals("qwen3.6", vm.modelName)
        assertEquals("Ollama", vm.providerName)
        assertTrue(vm.yoloUnlocked)
        assertEquals("high", vm.chat.effort)
    }

    @Test
    fun replyBlocksParsesMarkdownTablesCodeAndQuotes() {
        val md =
            """
            Вот что доступно:

            | Инструмент | Назначение |
            | --- | --- |
            | `run_shell` | Linux-команды |
            | `android_sh` | Android `/system/bin/sh` |

            > Работает прямо на телефоне

            ```kotlin
            println("ok")
            ```
            """.trimIndent()
        val blocks = replyBlocks(md)
        assertTrue(blocks.any { it is ReplyBlock.Table && it.headers == listOf("Инструмент", "Назначение") && it.rows.size == 2 })
        assertTrue(blocks.any { it is ReplyBlock.Quote && it.text.contains("прямо на телефоне") })
        assertTrue(blocks.any { it is ReplyBlock.Code && it.language == "kotlin" && it.text.contains("println") })
    }

    @Test
    fun prettifyModelIdMatchesTuiFormatting() {
        assertEquals("DeepSeek V4.1 Flash", prettifyModelId("deepseek-v4.1-flash"))
        assertEquals("Qwen3.6 35B A3B MTP @ IQ3_XXS", prettifyModelId("qwen3.6-35b-a3b-mtp@iq3_xxs"))
        assertEquals("Qwen3 Coder 30B", prettifyModelId("qwen3-coder-30b"))
        assertEquals("GPT 4o", prettifyModelId("gpt-4o"))
        assertEquals("Gemma 4 E4B IT", prettifyModelId("gemma-4-e4b-it"))
        assertEquals("Mock Model", prettifyModelId("mock-model"))
        assertEquals("DeepSeek V4.1 Flash", prettifyModelId("DeepSeek V4.1 Flash"))
        assertEquals("", prettifyModelId(""))
    }

    @Test
    fun forkFromCreatesNewBranchUpToSelectedTurn() = runTest {
        val vm =
            testVm(
                object : AgentClient {
                    override fun stream(connection: Connection, request: AgentRequest) = flow {
                        emit(AgentEvent.Text("Ответ на ${request.prompt}"))
                    }
                }
            )
        vm.send("Первый")
        advanceUntilIdle()
        vm.send("Второй")
        advanceUntilIdle()
        assertEquals(2, vm.chat.turns.size)
        val firstTurn = vm.chat.turns.first()
        vm.forkFrom(firstTurn)
        assertEquals(1, vm.chat.turns.size)
        assertEquals("Первый", vm.chat.turns.single().prompt)
        assertEquals(1, vm.history.size)
        assertEquals(2, vm.history.first().turns.size)
    }

    @Test
    fun compactContextStreamsInPlaceShrinksWindowAndSlicesSubsequentHistory() = runTest {
        var lastRequest: AgentRequest? = null
        var capturedCompact: CompactRequest? = null
        val vm =
            testVm(
                object : AgentClient {
                    override fun stream(connection: Connection, request: AgentRequest) = flow {
                        lastRequest = request
                        emit(AgentEvent.Usage(18_000, 1_500, 0))
                        emit(AgentEvent.Text("Ответ на ${request.prompt}"))
                    }

                    override fun compact(connection: Connection, request: CompactRequest) = flow {
                        capturedCompact = request
                        emit(CompactEvent.Delta("## Objective\n"))
                        emit(CompactEvent.Delta("Починить сборку"))
                        emit(
                            CompactEvent.Done(
                                summary = "## Objective\nПочинить сборку",
                                windowBefore = 19_500,
                                windowAfter = 2_400,
                                saved = 17_100,
                                inputTokens = 18_500,
                                outputTokens = 120,
                            )
                        )
                    }
                }
            )
        vm.send("Почини баг")
        advanceUntilIdle()
        assertEquals(19_500L, vm.contextUsedTokens)

        assertTrue(vm.compactContext("код и тесты"))
        advanceUntilIdle()

        assertEquals("код и тесты", capturedCompact?.focus)
        assertEquals(1, capturedCompact?.history?.size)
        val rec = vm.chat.compactions.single()
        assertEquals(CompactionState.Done, rec.state)
        assertEquals(19_500L, rec.windowBefore)
        assertEquals(2_400L, rec.windowAfter)
        assertEquals(2_400L, vm.contextUsedTokens)

        // Next turn after compaction only replays turns AFTER the boundary and carries summary
        vm.send("Что дальше?")
        advanceUntilIdle()
        assertTrue(lastRequest!!.history.isEmpty())
        assertEquals("## Objective\nПочинить сборку", lastRequest!!.summary)

        val localized = localizeCompactionHeadings("## Objective\n### Completed\n- done")
        assertTrue(localized.contains("Цель"))
        assertTrue(localized.contains("Выполнено"))
        val localizedEn = localizeCompactionHeadings("## Objective\n### Completed\n- done", en = true)
        assertTrue(localizedEn.contains("**Objective**"))
        assertTrue(localizedEn.contains("**Completed**"))
    }

    @Test
    fun localizationAndVoiceAndDistroCatalog() {
        assertTrue(resolveEnglish("en"))
        assertFalse(resolveEnglish("ru"))
        assertEquals("Select model", Panel.Models.localizedTitle(en = true))
        assertEquals("Выбор модели", Panel.Models.localizedTitle(en = false))

        val pcm = ByteArray(320)
        val wav = writeWavHeader(pcm, sampleRate = 16_000, channels = 1, bitsPerSample = 16)
        assertEquals(44 + pcm.size, wav.size)
        assertEquals("RIFF", String(wav, 0, 4, Charsets.US_ASCII))
        assertEquals("WAVE", String(wav, 8, 4, Charsets.US_ASCII))
        assertEquals(0f, pcmRmsLevel(shortArrayOf(0, 0, 0), 3), 0.001f)
        assertTrue(pcmRmsLevel(shortArrayOf(12000, -12000), 2) > 0.5f)

        val alpine = LinuxDistro.byId("alpine")
        assertTrue(alpine.recommended)
        assertEquals("apk add --no-cache git curl", alpine.installCommand(listOf("git", "curl")))
        val debian = LinuxDistro.byId("debian")
        assertTrue(debian.installCommand(listOf("git")).contains("apt-get install -y git"))
        val arch = LinuxDistro.byId("arch")
        assertEquals("pacman -Sy --noconfirm git", arch.installCommand(listOf("git")))
        val kali = LinuxDistro.byId("kali")
        assertTrue(kali.installCommand(listOf("nmap")).contains("apt-get install -y nmap"))
        val fedora = LinuxDistro.byId("fedora")
        assertEquals("dnf install -y git", fedora.installCommand(listOf("git")))
        assertTrue(LinuxDistro.catalog.size >= 6)

        val partial = PermissionStatus(files = true, mic = false, notifications = true)
        assertEquals(2, partial.grantedCount)
        assertEquals(3, partial.totalCount)
        assertFalse(partial.allGranted)
        val full = PermissionStatus(files = true, mic = true, notifications = true)
        assertTrue(full.allGranted)
        assertEquals(3, full.grantedCount)

        assertEquals("ru-RU", resolveVoiceLangTag("ru"))
        assertEquals("en-US", resolveVoiceLangTag("en"))
        assertEquals("", resolveVoiceLangTag("auto"))
        assertTrue(voiceAutoDetectLanguages().containsAll(listOf("ru-RU", "en-US")))
        assertEquals("ru", resolveWhisperLang("ru"))
        assertEquals("en", resolveWhisperLang("en"))
        assertNull(resolveWhisperLang("auto"))

        assertEquals("Auto", formatEffortLabel("auto"))
        assertEquals("Off", formatEffortLabel("off"))
        assertEquals("Low", formatEffortLabel("low"))
        assertEquals("Medium", formatEffortLabel("medium"))
        assertEquals("High", formatEffortLabel("high"))
        assertEquals("Extra High", formatEffortLabel("xhigh"))
        assertEquals("Max", formatEffortLabel("max"))

        assertEquals(0 to "uid=2000(shell)", LocalAdbManager.parseAdbExitOutput("uid=2000(shell)\n__FA_EXIT_1__:0\n", "__FA_EXIT_1__"))
        assertEquals(127 to "not found", LocalAdbManager.parseAdbExitOutput("not found\n__FA_EXIT_2__:127\n", "__FA_EXIT_2__"))
        assertEquals(-1 to "truncated output", LocalAdbManager.parseAdbExitOutput("truncated output", "__FA_EXIT_3__"))
        assertTrue(AdbDiscovery.isLocalPortValid(37123))
        assertFalse(AdbDiscovery.isLocalPortValid(0))
        assertFalse(AdbDiscovery.isLocalPortValid(70000))

        val trickyDiff = """
            --- a/notes.md
            +++ b/notes.md
            @@ -1,3 +1,3 @@
            --- old hr
            +++ new hr
             keep
        """.trimIndent()
        val parsedTricky = parseUnifiedDiffFiles(trickyDiff)
        assertEquals(1, parsedTricky.size)
        assertEquals("notes.md", parsedTricky.single().path)
        assertTrue(parsedTricky.single().lines.any { it is DiffLine.Removed && it.text == "-- old hr" })
        assertTrue(parsedTricky.single().lines.any { it is DiffLine.Added && it.text == "++ new hr" })

        val createdDiff = """
            --- /dev/null
            +++ b/test-tool.txt
            @@ -0,0 +1,1 @@
            +Тестовый файл.
        """.trimIndent()
        val created = parseUnifiedDiffFiles(createdDiff)
        assertEquals(1, created.size)
        assertTrue(created[0].isNew)
        assertEquals("test-tool.txt", created[0].path)
        assertEquals(1, created[0].added)
        assertEquals(0, created[0].removed)

        val editDiff = """
            --- a/test-tool.txt
            +++ b/test-tool.txt
            @@ -1,2 +1,2 @@
             Тестовый файл.
            -Эту строку добавил через apply_patch.
            +Новая строка для проверки.
        """.trimIndent()
        val edited = parseUnifiedDiffFiles(editDiff).single()
        assertEquals(1, edited.added)
        assertEquals(1, edited.removed)
        val removedLine = edited.lines.filterIsInstance<DiffLine.Removed>().single()
        val addedLine = edited.lines.filterIsInstance<DiffLine.Added>().single()
        assertTrue(removedLine.ranges.isNotEmpty())
        assertTrue(addedLine.ranges.isNotEmpty())

        // Passage breaks consecutive Reasoning/Tool work into separate "Worked for Xs >" blocks
        val r1 = ReasoningBlock().apply { value = "think 1" }
        val i1 = Inspections()
        val p1 = Passage().apply { value = "Intermediate reply" }
        val r2 = ReasoningBlock().apply { value = "think 2" }
        val a2 = AgentAction(1L, "edit", "a.kt", "")
        val p2 = Passage().apply { value = "Final reply" }
        val clusters = groupFeedClusters(listOf(r1, i1, p1, r2, a2, p2))
        assertEquals(4, clusters.size)
        assertTrue(clusters[0] is FeedCluster.Work && (clusters[0] as FeedCluster.Work).parts.size == 2)
        assertTrue(clusters[1] is FeedCluster.Text)
        assertTrue(clusters[2] is FeedCluster.Work && (clusters[2] as FeedCluster.Work).parts.size == 2)
        assertTrue(clusters[3] is FeedCluster.Text)
        assertEquals("6s", formatWorkDuration(6_400L, en = true))
        assertEquals("6 с", formatWorkDuration(6_400L, en = false))
        assertEquals("1m 12s", formatWorkDuration(72_000L, en = true))

        val faded =
            applyStreamingFade(
                androidx.compose.ui.text.AnnotatedString("Hello smooth streaming world"),
                androidx.compose.ui.graphics.Color.White,
                tailChars = 10,
            )
        assertEquals(28, faded.length)
        assertEquals(10, faded.spanStyles.size)
        assertTrue(faded.spanStyles.first().item.color.alpha > faded.spanStyles.last().item.color.alpha)

        val roleP = RoleTransition("planner", "deepseek-r1", "high")
        val roleE = RoleTransition("executor", "deepseek-v4.1-flash", "low")
        val roleClusters = groupFeedClusters(listOf(roleP, ReasoningBlock(), roleE, AgentAction(1L, "edit", "a.kt", "")))
        assertEquals(4, roleClusters.size)
        assertTrue(roleClusters[0] is FeedCluster.Role)
        assertTrue(roleClusters[1] is FeedCluster.Work)
        assertTrue(roleClusters[2] is FeedCluster.Role)
        assertTrue(roleClusters[3] is FeedCluster.Work)

        val prevLang = appLanguageEnglish
        try {
            appLanguageEnglish = false
            val contRu = Turn("$CONTINUATION_PREFIX\n\nИсходный запрос:\nтест", null, "m", Mode.Yolo)
            assertTrue(contRu.isContinuation)
            assertEquals("Продолжение задачи", contRu.title)

            appLanguageEnglish = true
            val contEn = Turn("$CONTINUATION_PREFIX_EN\n\nOriginal request:\ntest", null, "m", Mode.Yolo)
            assertTrue(contEn.isContinuation)
            assertEquals("Continued task", contEn.title)
        } finally {
            appLanguageEnglish = prevLang
        }
        val normal = Turn("Обычный запрос", null, "m", Mode.Yolo)
        assertFalse(normal.isContinuation)
    }

    @Test
    fun editTurnRewindsBeforePromptAndPrefillsDraft() = runTest {
        val vm =
            testVm(
                object : AgentClient {
                    override fun stream(connection: Connection, request: AgentRequest) = flow {
                        emit(AgentEvent.Text("Ок: ${request.prompt}"))
                    }
                }
            )
        vm.send("Шаг 1")
        advanceUntilIdle()
        vm.send("Шаг 2 с опечаткой")
        advanceUntilIdle()
        val second = vm.chat.turns[1]
        vm.editTurn(second)
        assertEquals(1, vm.chat.turns.size)
        assertEquals("Шаг 1", vm.chat.turns.single().prompt)
        assertEquals("Шаг 2 с опечаткой", vm.chat.draft)
    }

    @Test
    fun syntaxHighlighterColorizesKeywordsStringsCommentsAndDiff() {
        val p =
            SyntaxPalette(
                keyword = androidx.compose.ui.graphics.Color.Magenta,
                string = androidx.compose.ui.graphics.Color.Green,
                comment = androidx.compose.ui.graphics.Color.Gray,
                number = androidx.compose.ui.graphics.Color.Yellow,
                accent = androidx.compose.ui.graphics.Color.Cyan,
                diffAdd = androidx.compose.ui.graphics.Color.Green,
                diffRemove = androidx.compose.ui.graphics.Color.Red,
            )
        val kt = highlightCode("fun main() { val x = \"hi\" // ok\n}", "kotlin", p)
        assertTrue(kt.spanStyles.any { it.item.color == p.keyword })
        assertTrue(kt.spanStyles.any { it.item.color == p.string })
        assertTrue(kt.spanStyles.any { it.item.color == p.comment })

        val diff = highlightCode("@@ -1 +1 @@\n-old\n+new", "diff", p)
        assertTrue(diff.spanStyles.any { it.item.color == p.diffAdd })
        assertTrue(diff.spanStyles.any { it.item.color == p.diffRemove })
        assertEquals("rust", guessLanguage("main.rs"))
        assertEquals("kotlin", guessLanguage("Demo.kt"))
    }

    @Test
    fun stoppedTurnSupportsContinueAndRetryEvenAfterTools() = runTest {
        val prompts = mutableListOf<String>()
        val vm =
            testVm(
                object : AgentClient {
                    override fun stream(connection: Connection, request: AgentRequest) = flow {
                        prompts.add(request.prompt)
                        if (prompts.size == 1) {
                            emit(AgentEvent.Start(1, "run_shell", "echo 1", "/workspace", header = "Проверка"))
                            emit(AgentEvent.End(1, false, "1"))
                            emit(AgentEvent.Text("Начал выполнять задачу"))
                        } else {
                            emit(AgentEvent.Text("Завершено"))
                        }
                    }
                }
            )
        vm.send("Сделай задачу")
        advanceUntilIdle()
        val first = vm.chat.turns.single()
        first.stage = Stage.Stopped

        // 1) Continue from stopped carries prompt, completed action header, and partial text
        vm.continueFromStopped(first)
        advanceUntilIdle()
        assertEquals(2, vm.chat.turns.size)
        assertTrue(prompts[1].contains("Сделай задачу"))
        assertTrue(prompts[1].contains("Проверка"))
        assertTrue(prompts[1].contains("Начал выполнять задачу"))

        // 2) Retry stopped turn replays the original prompt as a new variant
        vm.chat.turns.removeAt(1)
        first.stage = Stage.Stopped
        vm.retryStoppedTurn(first)
        advanceUntilIdle()
        assertEquals(1, vm.chat.turns.size)
        assertEquals("Сделай задачу", prompts[2])
        assertEquals(2, vm.chat.turns.single().variants.size)
    }

    @Test
    fun stripAnsiRemovesTerminalEscapeSequences() {
        assertEquals("ok green", stripAnsi("\u001B[32mok\u001B[0m \u001B[1;34mgreen\u001B[0m"))
        assertEquals("plain text", stripAnsi("plain text"))
    }

    @Test
    fun contextWindowUsesLatestPlannerPromptNotCumulativeSum() {
        val vm = Demo()
        val turn = Turn("hi", null, "deepseek-v4.1-flash", Mode.Manual).apply {
            receive(AgentEvent.RoleSwitch("planner", "OpenCode", "deepseek-v4.1-flash", "high"))
            receive(AgentEvent.Usage(12_000L, 300L, 8_000L))
            receive(AgentEvent.RoleSwitch("executor", "OpenCode", "qwen3.6", "low"))
            receive(AgentEvent.Usage(10_000L, 500L, 4_000L))
            receive(AgentEvent.Usage(18_000L, 400L, 14_000L))
            receive(AgentEvent.Usage(25_000L, 200L, 20_000L, role = "subagent"))
            receive(AgentEvent.RoleSwitch("planner", "OpenCode", "deepseek-v4.1-flash", "high"))
            receive(AgentEvent.Usage(15_000L, 600L, 12_000L))
            stage = Stage.Done
        }
        vm.chat.turns.add(turn)

        // Cumulative totals include every request (planner + executor + subagent)
        assertEquals(80_000L, turn.inputTokens)
        assertEquals(2_000L, turn.outputTokens)
        assertEquals(58_000L, turn.cachedTokens)

        // Context window reflects ONLY the latest planner request (15k + 600), not 80k!
        assertEquals(15_000L, turn.lastPromptTokens)
        assertEquals(600L, turn.lastOutputTokens)
        assertEquals(15_600L, vm.contextUsedTokens)
    }

    @Test
    fun deleteChatArchivesLifetimeStats() {
        val vm = Demo()
        var persisted: SessionTotals? = null
        vm.onPersistStats = { persisted = it }

        val chat = Chat(Project("proj", "/workspace"))
        chat.turns.add(
            Turn("task", null, "m", Mode.Manual).apply {
                receive(AgentEvent.Start(1, "read", "a", "/workspace"))
                receive(AgentEvent.Usage(1_000L, 200L, 500L))
                durationMs = 3_000L
                stage = Stage.Done
            }
        )
        chat.compactions.add(
            CompactionRecord(chat.turns.single().id).apply {
                state = CompactionState.Done
                inputTokens = 400L
                outputTokens = 100L
            }
        )
        vm.history.add(chat)
        vm.deleteChat(chat)

        assertEquals(1, vm.archivedStats.chats)
        assertEquals(1, vm.archivedStats.turns)
        assertEquals(1, vm.archivedStats.actions)
        assertEquals(1_400L, vm.archivedStats.inputTokens)
        assertEquals(300L, vm.archivedStats.outputTokens)
        assertEquals(500L, vm.archivedStats.cachedTokens)
        assertEquals(3_000L, vm.archivedStats.durationMs)
        assertEquals(vm.archivedStats, persisted)
    }

    @Test
    fun tailReasoningPreviewKeepsLastLinesAndHandlesLongText() {
        val empty = tailReasoningPreview("")
        assertEquals("", empty.text)
        assertFalse(empty.truncated)

        val short = tailReasoningPreview("Line 1\nLine 2\nLine 3")
        assertEquals("Line 1\nLine 2\nLine 3", short.text)
        assertFalse(short.truncated)

        val manyLines = (1..20).joinToString("\n") { "Step $it" }
        val capped = tailReasoningPreview(manyLines)
        assertTrue(capped.truncated)
        val outLines = capped.text.split('\n')
        assertEquals(REASONING_PREVIEW_LINES, outLines.size)
        assertEquals("Step ${20 - REASONING_PREVIEW_LINES + 1}", outLines.first())
        assertEquals("Step 20", outLines.last())

        val hugeSingle = "word ".repeat(500) + "tail_end"
        val charCapped = tailReasoningPreview(hugeSingle)
        assertTrue(charCapped.truncated)
        assertTrue(charCapped.text.length <= REASONING_PREVIEW_MAX_CHARS)
        assertTrue(charCapped.text.endsWith("tail_end"))
    }
}
