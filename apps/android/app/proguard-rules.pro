# Keep JNI bridge methods called from native code
-keepclasseswithmembers class com.nectada.audio.AudioBridge {
    native <methods>;
}

# Keep kotlinx.serialization serializers, sealed ControlMessage hierarchy, and enums
-keepattributes *Annotation*, InnerClasses, Signature
-dontnote kotlinx.serialization.AnnotationsKt
-keepclassmembers class kotlinx.serialization.json.** {
    *** Companion;
}
-keep,includedescriptorclasses class com.nectada.net.**$$serializer { *; }
-keep class com.nectada.net.** { *; }
-keepclassmembers class com.nectada.net.** {
    *** Companion;
}
-keepclasseswithmembers class com.nectada.net.** {
    kotlinx.serialization.KSerializer serializer(...);
}
-keepclassmembers enum com.nectada.net.** {
    public static **[] values();
    public static ** valueOf(java.lang.String);
}
