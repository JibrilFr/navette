# The Rust core is called through JNA, which finds classes and fields by their names.
-keep class com.sun.jna.** { *; }
-keep class io.github.jibrilfr.navette.core.** { *; }
-dontwarn java.awt.**
