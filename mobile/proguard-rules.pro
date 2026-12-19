# Conscrypt legacy pre-Lollipop SSL adapters (unused on minSdk 28+)
-dontwarn com.android.org.conscrypt.SSLParametersImpl
-dontwarn org.apache.harmony.xnet.provider.jsse.SSLParametersImpl

# Keep Conscrypt / Spake2 JNI & crypto providers intact
-keep class org.conscrypt.** { *; }
-keep class io.github.muntashirakon.crypto.spake2.** { *; }
-keep class io.github.muntashirakon.adb.** { *; }

# Keep Termux terminal-emulator & terminal-view JNI bindings intact
-keep class com.termux.** { *; }
-dontwarn com.termux.**
