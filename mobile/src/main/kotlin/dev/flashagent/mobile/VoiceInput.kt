package dev.flashagent.mobile

import android.annotation.SuppressLint
import android.content.Context
import android.content.Intent
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaRecorder
import android.os.Build
import android.os.Bundle
import android.os.ParcelFileDescriptor
import android.speech.RecognitionListener
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.spring
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.io.ByteArrayOutputStream
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.Locale
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.math.abs
import kotlin.math.sqrt
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject

internal fun writeWavHeader(
    pcmBytes: ByteArray,
    sampleRate: Int = 16_000,
    channels: Int = 1,
    bitsPerSample: Int = 16,
): ByteArray {
    val byteRate = sampleRate * channels * bitsPerSample / 8
    val blockAlign = channels * bitsPerSample / 8
    val totalDataLen = pcmBytes.size + 36
    val header = ByteBuffer.allocate(44).order(ByteOrder.LITTLE_ENDIAN)
    header.put("RIFF".toByteArray(Charsets.US_ASCII))
    header.putInt(totalDataLen)
    header.put("WAVE".toByteArray(Charsets.US_ASCII))
    header.put("fmt ".toByteArray(Charsets.US_ASCII))
    header.putInt(16) // PCM chunk size
    header.putShort(1.toShort()) // PCM format
    header.putShort(channels.toShort())
    header.putInt(sampleRate)
    header.putInt(byteRate)
    header.putShort(blockAlign.toShort())
    header.putShort(bitsPerSample.toShort())
    header.put("data".toByteArray(Charsets.US_ASCII))
    header.putInt(pcmBytes.size)
    return header.array() + pcmBytes
}

internal fun resolveVoiceLangTag(mode: String): String =
    when (mode.trim().lowercase()) {
        "ru" -> "ru-RU"
        "en" -> "en-US"
        else -> "" // empty = detect language from speech (not device locale)
    }

internal fun voiceAutoDetectLanguages(): ArrayList<String> =
    arrayListOf("ru-RU", "en-US")

internal fun resolveWhisperLang(mode: String): String? =
    when (mode.trim().lowercase()) {
        "ru" -> "ru"
        "en" -> "en"
        else -> null
    }

internal fun pcmRmsLevel(samples: ShortArray, count: Int): Float {
    if (count <= 0) return 0f
    var sum = 0.0
    for (i in 0 until count) {
        val v = samples[i].toDouble() / 32768.0
        sum += v * v
    }
    val rms = sqrt(sum / count).toFloat()
    return (rms * 5.2f).coerceIn(0f, 1f)
}

internal enum class VoiceState {
    Idle,
    Listening,
    Transcribing,
}

internal class InlineVoiceController(
    private val context: Context,
    private val scope: CoroutineScope,
    private val onResult: (String) -> Unit,
    private val onError: (String) -> Unit,
) {
    var state by mutableStateOf(VoiceState.Idle)
        private set
    var level by mutableFloatStateOf(0f)
        private set
    var partial by mutableStateOf("")
        private set
    var elapsedSec by mutableIntStateOf(0)
        private set
    var activeBadge by mutableStateOf("on-device")
        private set
    var detectedLang by mutableStateOf("")
        private set

    val bars = mutableStateListOf<Float>().apply { repeat(14) { add(0.12f) } }

    private var recognizer: SpeechRecognizer? = null
    private var recordJob: Job? = null
    private var timerJob: Job? = null
    private var stopTimeoutJob: Job? = null
    private var pipeRead: ParcelFileDescriptor? = null
    private var pipeWrite: ParcelFileDescriptor? = null
    private val pipeWriteOwnedByJob = AtomicBoolean(false)
    private val pipeWriteClosed = AtomicBoolean(false)
    private val audioStopRequested = AtomicBoolean(false)
    private val committing = AtomicBoolean(false)
    private val pcmStream = ByteArrayOutputStream()
    private var baseDraft = ""
    private var currentVm: Demo? = null

    private fun pushBar(v: Float) {
        val clamped = v.coerceIn(0.1f, 1f)
        if (bars.size >= 14) bars.removeAt(0)
        bars.add(clamped)
        level = clamped
    }

    private fun resetBars() {
        for (i in bars.indices) bars[i] = 0.12f
        level = 0f
    }

    private fun startTimer() {
        timerJob?.cancel()
        elapsedSec = 0
        timerJob =
            scope.launch {
                while (isActive && state == VoiceState.Listening) {
                    delay(1000L)
                    elapsedSec++
                }
            }
    }

    fun start(vm: Demo) {
        if (state != VoiceState.Idle) return
        committing.set(false)
        stopTimeoutJob?.cancel()
        stopTimeoutJob = null
        currentVm = vm
        baseDraft = vm.chat.draft.trim()
        partial = ""
        detectedLang = ""
        resetBars()
        FlashSounds.playVoiceStart(context, vm.soundEffects)
        val useWhisper = vm.voiceEngine.equals("whisper", ignoreCase = true)
        if (useWhisper) {
            activeBadge = if (vm.whisperUrl.isNotBlank()) "whisper api" else "whisper"
            startWhisperRecording(vm)
        } else {
            activeBadge = "on-device"
            startOnDeviceRecognizer(vm)
        }
    }

    fun stopAndCommit() {
        when (state) {
            VoiceState.Idle, VoiceState.Transcribing -> return
            VoiceState.Listening -> {
                if (!committing.compareAndSet(false, true)) return
                FlashSounds.playVoiceStop(context, currentVm?.soundEffects ?: true)
                if (recognizer != null) {
                    if (pipeWrite != null || pipeWriteOwnedByJob.get()) {
                        // Signal EOF to SpeechRecognizer piped from AudioRecord
                        stopAudioRecorder(closeWriteOnly = true)
                    } else {
                        runCatching { recognizer?.stopListening() }
                    }
                    stopTimeoutJob?.cancel()
                    stopTimeoutJob =
                        scope.launch {
                            delay(450L)
                            if (state == VoiceState.Listening) {
                                val finalText = partial.trim()
                                timerJob?.cancel()
                                timerJob = null
                                cleanupRecognizer()
                                closePipes()
                                state = VoiceState.Idle
                                resetBars()
                                committing.set(false)
                                if (finalText.isNotEmpty()) commitText(finalText)
                            }
                        }
                } else {
                    val vm = currentVm
                    val prevJob = recordJob
                    audioStopRequested.set(true)
                    prevJob?.cancel()
                    recordJob = null
                    timerJob?.cancel()
                    timerJob = null
                    state = VoiceState.Transcribing
                    scope.launch {
                        prevJob?.join()
                        if (!committing.get() || state != VoiceState.Transcribing) return@launch
                        val pcm = synchronized(pcmStream) { pcmStream.toByteArray() }
                        if (pcm.size < 3200 || vm == null) {
                            state = VoiceState.Idle
                            resetBars()
                            committing.set(false)
                            return@launch
                        }
                        val res = transcribeWhisper(vm, pcm)
                        if (!committing.get() || state != VoiceState.Transcribing) return@launch
                        state = VoiceState.Idle
                        resetBars()
                        committing.set(false)
                        res.onSuccess { text ->
                            val clean = text.trim()
                            if (clean.isNotEmpty()) commitText(clean)
                            else onError(tr(vm.isEnglish, "Речь не распознана.", "No speech detected."))
                        }.onFailure { err ->
                            onError(
                                err.message
                                    ?: tr(vm.isEnglish, "Ошибка Whisper.", "Whisper error.")
                            )
                        }
                    }
                }
            }
        }
    }

    fun cancel() {
        stopTimeoutJob?.cancel()
        stopTimeoutJob = null
        timerJob?.cancel()
        timerJob = null
        committing.set(false)
        cleanupRecognizer()
        stopAudioRecorder()
        closePipes()
        synchronized(pcmStream) { pcmStream.reset() }
        partial = ""
        detectedLang = ""
        resetBars()
        state = VoiceState.Idle
    }

    fun release() {
        cancel()
    }

    private fun commitText(spoken: String) {
        val merged = if (baseDraft.isBlank()) spoken else "$baseDraft $spoken"
        onResult(merged)
    }

    private fun cleanupRecognizer() {
        recognizer?.let {
            runCatching { it.cancel() }
            runCatching { it.destroy() }
        }
        recognizer = null
    }

    private fun closeWriteFdOnce(fd: ParcelFileDescriptor?) {
        if (fd != null && pipeWriteClosed.compareAndSet(false, true)) {
            runCatching { fd.close() }
        }
    }

    private fun closePipes() {
        if (!pipeWriteOwnedByJob.get()) {
            closeWriteFdOnce(pipeWrite)
        }
        pipeWrite = null
        pipeRead?.let { runCatching { it.close() } }
        pipeRead = null
    }

    private fun stopAudioRecorder(closeWriteOnly: Boolean = false) {
        audioStopRequested.set(true)
        recordJob?.cancel()
        recordJob = null
        if (closeWriteOnly) {
            // recordJob owns writeFd and will stop/release AudioRecord and close writeFd in finally.
            if (!pipeWriteOwnedByJob.get()) {
                closeWriteFdOnce(pipeWrite)
            }
            pipeWrite = null
        }
    }

    fun restartWithLanguage(vm: Demo, nextLang: String) {
        vm.voiceLanguage = nextLang
        if (state == VoiceState.Listening) {
            val savedBase = baseDraft
            cancel()
            baseDraft = savedBase
            currentVm = vm
            val useWhisper = vm.voiceEngine.equals("whisper", ignoreCase = true)
            if (useWhisper) {
                activeBadge = if (vm.whisperUrl.isNotBlank()) "whisper api" else "whisper"
                startWhisperRecording(vm)
            } else {
                activeBadge = "on-device"
                startOnDeviceRecognizer(vm, forceSystemFallback = false)
            }
        }
    }

    @SuppressLint("MissingPermission")
    private fun startAudioPipeForRecognizer(): ParcelFileDescriptor? {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return null
        val sampleRate = 16_000
        val minBuf =
            AudioRecord.getMinBufferSize(
                sampleRate,
                AudioFormat.CHANNEL_IN_MONO,
                AudioFormat.ENCODING_PCM_16BIT,
            )
        if (minBuf <= 0) return null
        val rec =
            runCatching {
                AudioRecord(
                    MediaRecorder.AudioSource.VOICE_RECOGNITION,
                    sampleRate,
                    AudioFormat.CHANNEL_IN_MONO,
                    AudioFormat.ENCODING_PCM_16BIT,
                    maxOf(minBuf, sampleRate * 2),
                )
            }.getOrNull()
        if (rec == null || rec.state != AudioRecord.STATE_INITIALIZED) {
            runCatching { rec?.release() }
            return null
        }
        val fds = runCatching { ParcelFileDescriptor.createPipe() }.getOrNull()
        if (fds == null) {
            runCatching { rec.release() }
            return null
        }
        val readFd = fds[0]
        val writeFd = fds[1]
        val started =
            runCatching {
                rec.startRecording()
                rec.recordingState == AudioRecord.RECORDSTATE_RECORDING
            }.getOrDefault(false)
        if (!started) {
            runCatching { rec.stop() }
            runCatching { rec.release() }
            runCatching { readFd.close() }
            runCatching { writeFd.close() }
            return null
        }
        pipeRead = readFd
        pipeWrite = writeFd
        pipeWriteClosed.set(false)
        pipeWriteOwnedByJob.set(true)
        audioStopRequested.set(false)

        recordJob =
            scope.launch(Dispatchers.IO) {
                val out = ParcelFileDescriptor.AutoCloseOutputStream(writeFd)
                val shorts = ShortArray(1024)
                val bytes = ByteArray(shorts.size * 2)
                var ticks = 0
                try {
                    while (
                        isActive &&
                            !audioStopRequested.get() &&
                            rec.recordingState == AudioRecord.RECORDSTATE_RECORDING
                    ) {
                        val read = rec.read(shorts, 0, shorts.size)
                        if (read > 0) {
                            ByteBuffer.wrap(bytes, 0, read * 2)
                                .order(ByteOrder.LITTLE_ENDIAN)
                                .asShortBuffer()
                                .put(shorts, 0, read)
                            out.write(bytes, 0, read * 2)
                            if (++ticks % 2 == 0) {
                                val rms = pcmRmsLevel(shorts, read)
                                withContext(Dispatchers.Main) { pushBar(rms) }
                            }
                        } else if (read < 0) {
                            break
                        }
                    }
                } catch (_: Exception) {
                } finally {
                    runCatching { rec.stop() }
                    runCatching { rec.release() }
                    if (pipeWriteClosed.compareAndSet(false, true)) {
                        runCatching { out.close() }
                    }
                    pipeWriteOwnedByJob.set(false)
                }
            }
        return readFd
    }

    private fun startOnDeviceRecognizer(
        vm: Demo,
        forceSystemFallback: Boolean = false,
        useAudioPipe: Boolean = true,
    ) {
        val en = vm.isEnglish
        val useOnDevice =
            !forceSystemFallback &&
                Build.VERSION.SDK_INT >= Build.VERSION_CODES.S &&
                SpeechRecognizer.isOnDeviceRecognitionAvailable(context)
        val hasStandard = SpeechRecognizer.isRecognitionAvailable(context)
        if (!useOnDevice && !hasStandard) {
            onError(
                tr(
                    en,
                    "Распознавание речи недоступно. Переключись на Whisper в Настройках.",
                    "Speech recognition unavailable. Switch to Whisper in Settings.",
                )
            )
            return
        }
        val sr =
            if (useOnDevice && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                activeBadge = "on-device"
                SpeechRecognizer.createOnDeviceSpeechRecognizer(context)
            } else {
                activeBadge = "speech"
                SpeechRecognizer.createSpeechRecognizer(context)
            }
        recognizer = sr
        state = VoiceState.Listening
        startTimer()

        val pipedFd =
            if (useAudioPipe && Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                startAudioPipeForRecognizer()
            } else null

        val langTag = resolveVoiceLangTag(vm.voiceLanguage)
        val autoDetect = langTag.isEmpty()
        val intent =
            Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH).apply {
                putExtra(
                    RecognizerIntent.EXTRA_LANGUAGE_MODEL,
                    RecognizerIntent.LANGUAGE_MODEL_FREE_FORM,
                )
                putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, true)
                putExtra(RecognizerIntent.EXTRA_ONLY_RETURN_LANGUAGE_PREFERENCE, false)
                if (pipedFd != null && Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                    putExtra(RecognizerIntent.EXTRA_AUDIO_SOURCE, pipedFd)
                    putExtra(RecognizerIntent.EXTRA_AUDIO_SOURCE_CHANNEL_COUNT, 1)
                    putExtra(
                        RecognizerIntent.EXTRA_AUDIO_SOURCE_ENCODING,
                        AudioFormat.ENCODING_PCM_16BIT,
                    )
                    putExtra(RecognizerIntent.EXTRA_AUDIO_SOURCE_SAMPLING_RATE, 16_000)
                }
                if (autoDetect) {
                    val allowed = voiceAutoDetectLanguages()
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                        putExtra(RecognizerIntent.EXTRA_ENABLE_LANGUAGE_DETECTION, true)
                        putStringArrayListExtra(
                            RecognizerIntent.EXTRA_LANGUAGE_DETECTION_ALLOWED_LANGUAGES,
                            allowed,
                        )
                        putExtra(
                            RecognizerIntent.EXTRA_ENABLE_LANGUAGE_SWITCH,
                            RecognizerIntent.LANGUAGE_SWITCH_QUICK_RESPONSE,
                        )
                        putStringArrayListExtra(
                            RecognizerIntent.EXTRA_LANGUAGE_SWITCH_ALLOWED_LANGUAGES,
                            allowed,
                        )
                    } else {
                        putStringArrayListExtra(
                            "android.speech.extra.LANGUAGE_DETECTION_ALLOWED_LANGUAGES",
                            allowed,
                        )
                        putExtra("android.speech.extra.ENABLE_LANGUAGE_DETECTION", true)
                    }
                } else {
                    putExtra(RecognizerIntent.EXTRA_LANGUAGE, langTag)
                    putExtra(RecognizerIntent.EXTRA_LANGUAGE_PREFERENCE, langTag)
                }
            }

        sr.setRecognitionListener(
            object : RecognitionListener {
                override fun onReadyForSpeech(params: Bundle?) {}
                override fun onBeginningOfSpeech() {}
                override fun onRmsChanged(rmsdB: Float) {
                    if (pipedFd == null) {
                        val norm = ((rmsdB + 2f) / 12f).coerceIn(0.1f, 1f)
                        pushBar(norm)
                    }
                }
                override fun onBufferReceived(buffer: ByteArray?) {}
                override fun onEndOfSpeech() {}
                override fun onError(error: Int) {
                    if (state != VoiceState.Listening) return
                    val fallback = partial.trim()
                    val shouldRetryWithoutPipe =
                        pipedFd != null &&
                            fallback.isEmpty() &&
                            (error == SpeechRecognizer.ERROR_AUDIO ||
                                error == SpeechRecognizer.ERROR_CLIENT ||
                                error == 12 ||
                                error == 13)
                    val shouldRetrySystem =
                        !shouldRetryWithoutPipe &&
                            useOnDevice &&
                            hasStandard &&
                            fallback.isEmpty() &&
                            (error == 12 /* ERROR_LANGUAGE_NOT_SUPPORTED */ ||
                                error == 13 /* ERROR_LANGUAGE_UNAVAILABLE */ ||
                                error == 11 /* ERROR_SERVER_DISCONNECTED */ ||
                                error == SpeechRecognizer.ERROR_RECOGNIZER_BUSY)
                    stopTimeoutJob?.cancel()
                    stopTimeoutJob = null
                    timerJob?.cancel()
                    timerJob = null
                    committing.set(false)
                    cleanupRecognizer()
                    stopAudioRecorder()
                    closePipes()
                    if (shouldRetryWithoutPipe) {
                        state = VoiceState.Idle
                        startOnDeviceRecognizer(vm, forceSystemFallback = forceSystemFallback, useAudioPipe = false)
                        return
                    }
                    if (shouldRetrySystem) {
                        state = VoiceState.Idle
                        startOnDeviceRecognizer(vm, forceSystemFallback = true, useAudioPipe = useAudioPipe)
                        return
                    }
                    state = VoiceState.Idle
                    resetBars()
                    if (fallback.isNotEmpty()) {
                        commitText(fallback)
                    } else if (error != SpeechRecognizer.ERROR_NO_MATCH && error != SpeechRecognizer.ERROR_CLIENT) {
                        val msg =
                            when (error) {
                                SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS ->
                                    tr(en, "Нет доступа к микрофону.", "Microphone permission denied.")
                                SpeechRecognizer.ERROR_AUDIO ->
                                    tr(en, "Ошибка записи аудио.", "Audio recording error.")
                                SpeechRecognizer.ERROR_NETWORK, SpeechRecognizer.ERROR_NETWORK_TIMEOUT ->
                                    tr(en, "Нет сети для распознавания.", "Network error during recognition.")
                                12, 13 ->
                                    tr(
                                        en,
                                        "Языковой пакет ${langTag.ifBlank { "RU/EN" }} не установлен. Проверь Настройки Android → Речь.",
                                        "Language pack ${langTag.ifBlank { "RU/EN" }} not installed. Check Android Speech settings.",
                                    )
                                else ->
                                    tr(en, "Не удалось распознать речь ($error).", "Speech recognition failed ($error).")
                            }
                        onError(msg)
                    }
                }
                override fun onResults(results: Bundle?) {
                    val text =
                        results
                            ?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)
                            ?.firstOrNull()
                            ?.trim()
                            .orEmpty()
                            .ifBlank { partial.trim() }
                    stopTimeoutJob?.cancel()
                    stopTimeoutJob = null
                    timerJob?.cancel()
                    timerJob = null
                    committing.set(false)
                    cleanupRecognizer()
                    stopAudioRecorder()
                    closePipes()
                    state = VoiceState.Idle
                    resetBars()
                    if (text.isNotEmpty()) commitText(text)
                }
                override fun onPartialResults(partialResults: Bundle?) {
                    val text =
                        partialResults
                            ?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)
                            ?.firstOrNull()
                            ?.trim()
                            .orEmpty()
                    if (text.isNotEmpty()) {
                        partial = text
                        commitText(text)
                    }
                }
                override fun onEvent(eventType: Int, params: Bundle?) {}
                override fun onLanguageDetection(results: Bundle) {
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                        val lang = results.getString(SpeechRecognizer.DETECTED_LANGUAGE).orEmpty()
                        if (lang.isNotBlank()) {
                            detectedLang = lang.substringBefore('-').uppercase(Locale.US)
                        }
                    }
                }
            }
        )
        runCatching { sr.startListening(intent) }.onFailure { err ->
            stopTimeoutJob?.cancel()
            stopTimeoutJob = null
            timerJob?.cancel()
            timerJob = null
            committing.set(false)
            cleanupRecognizer()
            stopAudioRecorder()
            closePipes()
            when {
                pipedFd != null -> {
                    state = VoiceState.Idle
                    startOnDeviceRecognizer(vm, forceSystemFallback = forceSystemFallback, useAudioPipe = false)
                }
                useOnDevice && hasStandard -> {
                    state = VoiceState.Idle
                    startOnDeviceRecognizer(vm, forceSystemFallback = true, useAudioPipe = useAudioPipe)
                }
                else -> {
                    state = VoiceState.Idle
                    onError(err.message ?: tr(en, "Ошибка запуска микрофона.", "Could not start microphone."))
                }
            }
        }
    }

    @SuppressLint("MissingPermission")
    private fun startWhisperRecording(vm: Demo) {
        val en = vm.isEnglish
        val sampleRate = 16_000
        val minBuf =
            AudioRecord.getMinBufferSize(
                sampleRate,
                AudioFormat.CHANNEL_IN_MONO,
                AudioFormat.ENCODING_PCM_16BIT,
            )
        if (minBuf <= 0) {
            onError(tr(en, "Микрофон недоступен.", "Microphone unavailable."))
            return
        }
        val rec =
            runCatching {
                AudioRecord(
                    MediaRecorder.AudioSource.VOICE_RECOGNITION,
                    sampleRate,
                    AudioFormat.CHANNEL_IN_MONO,
                    AudioFormat.ENCODING_PCM_16BIT,
                    maxOf(minBuf, sampleRate * 2),
                )
            }.getOrNull()
        if (rec == null || rec.state != AudioRecord.STATE_INITIALIZED) {
            runCatching { rec?.release() }
            onError(tr(en, "Не удалось открыть микрофон.", "Failed to initialize microphone."))
            return
        }
        val started =
            runCatching {
                rec.startRecording()
                rec.recordingState == AudioRecord.RECORDSTATE_RECORDING
            }.getOrDefault(false)
        if (!started) {
            runCatching { rec.stop() }
            runCatching { rec.release() }
            onError(tr(en, "Не удалось запустить запись аудио.", "Failed to start audio recording."))
            return
        }
        synchronized(pcmStream) { pcmStream.reset() }
        audioStopRequested.set(false)
        state = VoiceState.Listening
        startTimer()

        recordJob =
            scope.launch(Dispatchers.IO) {
                val shorts = ShortArray(1024)
                val bytes = ByteArray(shorts.size * 2)
                var ticks = 0
                try {
                    while (
                        isActive &&
                            !audioStopRequested.get() &&
                            rec.recordingState == AudioRecord.RECORDSTATE_RECORDING
                    ) {
                        val read = rec.read(shorts, 0, shorts.size)
                        if (read > 0) {
                            ByteBuffer.wrap(bytes, 0, read * 2)
                                .order(ByteOrder.LITTLE_ENDIAN)
                                .asShortBuffer()
                                .put(shorts, 0, read)
                            synchronized(pcmStream) {
                                pcmStream.write(bytes, 0, read * 2)
                            }
                            if (++ticks % 2 == 0) {
                                val rms = pcmRmsLevel(shorts, read)
                                withContext(Dispatchers.Main) { pushBar(rms) }
                            }
                        } else if (read < 0) {
                            break
                        }
                    }
                } catch (_: Exception) {
                } finally {
                    runCatching { rec.stop() }
                    runCatching { rec.release() }
                }
            }
    }

    private suspend fun transcribeWhisper(vm: Demo, pcm: ByteArray): Result<String> =
        withContext(Dispatchers.IO) {
            runCatching {
                val en = vm.isEnglish
                val wavBytes = writeWavHeader(pcm)
                val customUrl = vm.whisperUrl.trim()
                if (customUrl.isNotEmpty()) {
                    val endpoint =
                        if (customUrl.contains("/audio/transcriptions")) customUrl
                        else customUrl.trimEnd('/') + "/audio/transcriptions"
                    val parsedUrl = URL(endpoint)
                    val scheme = parsedUrl.protocol.lowercase(Locale.US)
                    check(scheme == "http" || scheme == "https") {
                        tr(
                            en,
                            "URL Whisper API должен начинаться с http:// или https://.",
                            "Whisper API URL must use http:// or https://.",
                        )
                    }
                    val lang = resolveWhisperLang(vm.voiceLanguage)
                    val boundary = "----FlashAgentVoice${System.currentTimeMillis()}"
                    val conn =
                        (parsedUrl.openConnection() as HttpURLConnection).apply {
                            requestMethod = "POST"
                            doOutput = true
                            connectTimeout = 12_000
                            readTimeout = 45_000
                            setRequestProperty("Content-Type", "multipart/form-data; boundary=$boundary")
                        }
                    try {
                        conn.outputStream.buffered().use { out ->
                            fun writeUtf8(s: String) = out.write(s.toByteArray(Charsets.UTF_8))
                            writeUtf8("--$boundary\r\n")
                            writeUtf8("Content-Disposition: form-data; name=\"model\"\r\n\r\n")
                            writeUtf8(vm.whisperModel.ifBlank { "whisper-1" } + "\r\n")
                            if (lang != null) {
                                writeUtf8("--$boundary\r\n")
                                writeUtf8("Content-Disposition: form-data; name=\"language\"\r\n\r\n")
                                writeUtf8("$lang\r\n")
                            }
                            writeUtf8("--$boundary\r\n")
                            writeUtf8("Content-Disposition: form-data; name=\"file\"; filename=\"voice.wav\"\r\n")
                            writeUtf8("Content-Type: audio/wav\r\n\r\n")
                            out.write(wavBytes)
                            writeUtf8("\r\n--$boundary--\r\n")
                        }
                        val code = conn.responseCode
                        val body =
                            (if (code in 200..299) conn.inputStream else conn.errorStream)
                                ?.bufferedReader(Charsets.UTF_8)
                                ?.use { it.readText() }
                                .orEmpty()
                        check(code in 200..299) { "Whisper HTTP $code: ${body.take(180)}" }
                        val json = runCatching { JSONObject(body) }.getOrNull()
                        json?.optString("text", "")?.takeIf { it.isNotBlank() } ?: body.trim()
                    } finally {
                        conn.disconnect()
                    }
                } else {
                    val sandbox = vm.androidAgent?.sandbox
                    check(sandbox != null && sandbox.isInstalled) {
                        tr(
                            en,
                            "Для локального Whisper установи Linux-песочницу или укажи URL Whisper API в Настройках.",
                            "Install a Linux sandbox for local Whisper or set a Whisper API URL in Settings.",
                        )
                    }
                    val modelName = vm.whisperModel.ifBlank { "ggml-tiny.bin" }.trim()
                    check(Regex("^[a-zA-Z0-9._-]+$").matches(modelName)) {
                        tr(
                            en,
                            "Некорректное имя модели Whisper: $modelName",
                            "Invalid Whisper model name: $modelName",
                        )
                    }
                    val wavFile = File(sandbox.rootfs, "tmp/flash_voice.wav").apply {
                        parentFile?.mkdirs()
                        writeBytes(wavBytes)
                    }
                    val langFlag = resolveWhisperLang(vm.voiceLanguage)?.let { "-l $it" } ?: "-l auto"
                    val cmd =
                        "if command -v whisper-cli >/dev/null 2>&1; then BIN=whisper-cli; " +
                            "elif [ -x /usr/local/bin/whisper-cli ]; then BIN=/usr/local/bin/whisper-cli; " +
                            "else echo '__NO_WHISPER__'; exit 127; fi; " +
                            "MODEL=\"/root/.whisper/$modelName\"; " +
                            "if [ ! -f \"\$MODEL\" ]; then echo '__NO_MODEL__'; exit 126; fi; " +
                            "\"\$BIN\" -m \"\$MODEL\" -f /tmp/flash_voice.wav $langFlag --no-timestamps -nt 2>&1"
                    val res =
                        try {
                            sandbox.exec(cmd)
                        } finally {
                            wavFile.delete()
                        }
                    when {
                        res.output.contains("__NO_WHISPER__") ->
                            error(
                                tr(
                                    en,
                                    "whisper-cli не установлен в песочнице. Установи whisper.cpp или укажи Whisper API URL в Настройках.",
                                    "whisper-cli is not installed in the sandbox. Install whisper.cpp or set a Whisper API URL in Settings.",
                                )
                            )
                        res.output.contains("__NO_MODEL__") ->
                            error(
                                tr(
                                    en,
                                    "Модель $modelName не найдена. Скачай её в Настройки → Общие → Голос.",
                                    "Model $modelName not found. Download it in Settings → General → Voice.",
                                )
                            )
                        res.exitCode != 0 ->
                            error("whisper-cli (${res.exitCode}): ${res.output.take(200)}")
                        else ->
                            res.output.lines()
                                .filter { it.isNotBlank() && !it.startsWith("whisper_") && !it.startsWith("main:") }
                                .joinToString(" ")
                                .trim()
                    }
                }
            }
        }
}

@Composable
internal fun VoiceRecorderBar(
    controller: InlineVoiceController,
    vm: Demo,
    en: Boolean,
    modifier: Modifier = Modifier,
) {
    val listening = controller.state == VoiceState.Listening
    val transcribing = controller.state == VoiceState.Transcribing
    val secs = controller.elapsedSec
    val timer = "%d:%02d".format(Locale.US, secs / 60, secs % 60)
    val langLabel =
        when (vm.voiceLanguage.lowercase()) {
            "en" -> "EN"
            "ru" -> "RU"
            else -> controller.detectedLang.ifBlank { "AUTO" }
        }

    Row(
        modifier = modifier.fillMaxWidth().height(44.dp).padding(horizontal = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Box(
            Modifier.size(30.dp)
                .clip(CircleShape)
                .background(elevated)
                .clickable { controller.cancel() },
            contentAlignment = Alignment.Center,
        ) {
            Icon(Icons.Rounded.Close, tr(en, "Отменить", "Cancel"), Modifier.size(15.dp), muted)
        }

        if (transcribing) {
            CircularProgressIndicator(Modifier.size(14.dp), strokeWidth = 1.7.dp, color = accent)
            Text(
                tr(en, "Расшифровываю…", "Transcribing…"),
                Modifier.weight(1f),
                fontSize = 13.sp,
                color = ink.copy(0.85f),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        } else if (controller.partial.isNotBlank()) {
            Text(
                text = controller.partial,
                Modifier.weight(1f),
                fontSize = 14.sp,
                color = ink,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        } else {
            Row(
                Modifier.weight(1f),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(3.dp),
            ) {
                controller.bars.forEach { sample ->
                    val h by animateDpAsState(
                        targetValue = (4f + sample * 14f).dp,
                        animationSpec = spring(dampingRatio = 0.65f, stiffness = 420f),
                        label = "VoiceBar",
                    )
                    Box(
                        Modifier.width(2.5.dp)
                            .height(h)
                            .clip(RoundedCornerShape(2.dp))
                            .background(if (listening) accent else muted.copy(0.5f))
                    )
                }
                Spacer(Modifier.width(6.dp))
                Text(
                    timer,
                    fontFamily = FontFamily.Monospace,
                    fontSize = 11.5.sp,
                    color = ink.copy(0.82f),
                    fontWeight = FontWeight.Medium,
                )
            }
        }

        if (!transcribing) {
            FlashBadge(
                text = langLabel,
                tint = accent,
                modifier =
                    Modifier.clickable {
                        val next =
                            when (vm.voiceLanguage.lowercase()) {
                                "ru" -> "en"
                                "en" -> "auto"
                                else -> "ru"
                            }
                        controller.restartWithLanguage(vm, next)
                    },
            )
        }

        if (listening) {
            Box(
                Modifier.size(28.dp)
                    .springPress(.82f)
                    .clip(CircleShape)
                    .background(accent)
                    .clickable { controller.stopAndCommit() },
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    Icons.Rounded.Check,
                    tr(en, "Готово", "Done"),
                    Modifier.size(16.dp),
                    MaterialTheme.colorScheme.onPrimary,
                )
            }
        }
    }
}
