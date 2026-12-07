# Rust (JNI) looks these up by name, so keep the app's own classes as they are.
# The app is small; the generated wry rules (kotlin-wry/proguard-wry.pro) are added too.
-keep class app.tidemark.** { *; }
-keepclassmembers class app.tidemark.** { native <methods>; }
