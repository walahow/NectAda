# Keep JNI bridge methods called from native code
-keepclasseswithmembers class com.nectada.audio.AudioBridge {
    native <methods>;
}

# Keep kotlinx.serialization serializers
-keepattributes *Annotation*, InnerClasses
-dontnote kotlinx.serialization.AnnotationsKt
-keepclassmembers class kotlinx.serialization.json.** {
    *** Companion;
}
-keepclasseswithmembers class com.nectada.net.** {
    kotlinx.serialization.KSerializer serializer(...);
}
