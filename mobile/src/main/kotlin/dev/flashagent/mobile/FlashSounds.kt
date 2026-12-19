package dev.flashagent.mobile

import android.content.Context
import android.net.Uri
import androidx.annotation.RawRes

/**
 * In-app feedback relies on native HapticFeedback and native Android system
 * notifications rather than synthetic audio chimes.
 */
internal object FlashSounds {
    fun warmup(context: Context) {}

    fun playVoiceStart(context: Context, enabled: Boolean) {}

    fun playVoiceStop(context: Context, enabled: Boolean) {}

    fun playDone(context: Context, enabled: Boolean) {}

    fun playApproval(context: Context, enabled: Boolean) {}

    fun rawSoundUri(context: Context, @RawRes resId: Int): Uri =
        Uri.parse("android.resource://${context.packageName}/$resId")
}
