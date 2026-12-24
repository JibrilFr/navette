import javax.inject.Inject

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
    alias(libs.plugins.ktlint)
    alias(libs.plugins.detekt)
}

/** The same as the workspace: 1.2.3. */
val version =
    Regex("""(?m)^version = "(\d+)\.(\d+)\.(\d+)"$""")
        .find(rootProject.file("../Cargo.toml").readText())!!
        .groupValues
        .drop(1)
        .map(String::toInt)

android {
    namespace = "io.github.jibrilfr.navette"
    ndkVersion = "30.0.16248370"
    compileSdk {
        version = release(37) { minorApiLevel = 2 }
    }

    defaultConfig {
        applicationId = "io.github.jibrilfr.navette"
        // Android 10: background clipboard and foreground-service rules are stable from there on.
        minSdk = 29
        targetSdk = 37
        // Android only installs a version whose number is larger.
        versionCode = version.fold(0) { code, part -> code * 1000 + part }
        versionName = version.joinToString(".")
        // Phones, and the emulator.
        ndk { abiFilters += listOf("arm64-v8a", "x86_64") }
    }

    buildTypes {
        debug {
            // A development build lives side by side with an installed release.
            applicationIdSuffix = ".dev"
            versionNameSuffix = "-dev"
        }
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    // The language of the app can be chosen in Android: each phone keeps all of them.
    bundle { language { enableSplit = false } }

    // Android Lint, strict: every warning fails the check, and nothing is set aside (no baseline).
    lint {
        abortOnError = true
        warningsAsErrors = true
        checkAllWarnings = true
        checkDependencies = true
        // Library updates are proposed by Dependabot, not by Lint.
        disable += setOf("GradleDependency", "NewerVersionAvailable", "AndroidGradlePluginVersion")
        // JNA can also draw on desktop windows, with classes that Android does not have. Nothing here uses them.
        disable += "InvalidPackage"
        // Links the passwords of an app to a website. Navette has no website, and only saves the recovery words.
        disable += "CredManMissingDal"
        // Before Android 14, saving a password needs a Google library: the button is only shown from Android 14.
        disable += "CredentialDependency"
        // Displayed texts go in res/values/strings.xml. For Compose, see HardcodedTextTest.
        error += setOf("HardcodedText", "MissingTranslation")
    }
}

ktlint {
    version.set(libs.versions.ktlint.cli)
}

detekt {
    buildUponDefaultConfig = true
    allRules = false
    config.setFrom(rootProject.file("config/detekt.yml"))
}

/** Builds the Rust core for Android. Cargo knows by itself what changed, so the task always runs. */
abstract class BuildCore
    @Inject
    constructor(
        private val commands: ExecOperations,
    ) : DefaultTask() {
        @get:Internal abstract val workspace: DirectoryProperty

        @get:Input abstract val abis: ListProperty<String>

        @get:Input abstract val minSdk: Property<Int>

        @get:Input abstract val ndk: Property<String>

        @get:Input abstract val release: Property<Boolean>

        @get:OutputDirectory abstract val libraries: DirectoryProperty

        @TaskAction
        fun build() {
            commands.exec {
                workingDir(workspace)
                environment("ANDROID_NDK_HOME", ndk.get())
                commandLine("cargo", "ndk", "--platform", minSdk.get().toString(), "-o", libraries.get().asFile.path)
                abis.get().forEach { args("-t", it) }
                args("build", "--locked", "-p", "navette-ffi", "--lib")
                if (release.get()) args("--release")
            }
        }
    }

/** Writes the Kotlin side of the core. */
abstract class GenerateBindings
    @Inject
    constructor(
        private val commands: ExecOperations,
    ) : DefaultTask() {
        @get:Internal abstract val workspace: DirectoryProperty

        @get:InputDirectory
        @get:PathSensitive(PathSensitivity.RELATIVE)
        abstract val libraries: DirectoryProperty

        @get:OutputDirectory abstract val sources: DirectoryProperty

        @TaskAction
        fun generate() {
            val library =
                libraries
                    .get()
                    .asFile
                    .walk()
                    .first { it.name == "libnavette_ffi.so" }
            commands.exec {
                workingDir(workspace)
                commandLine("cargo", "run", "--locked", "-q", "-p", "navette-ffi", "--features", "bindgen")
                args("--bin", "uniffi-bindgen", "--", "generate", "--library", library.path)
                args("--language", "kotlin", "--no-format", "--out-dir", sources.get().asFile.path)
            }
        }
    }

androidComponents {
    onVariants { variant ->
        val name = variant.name.replaceFirstChar(Char::uppercase)
        val root = rootProject.layout.projectDirectory.dir("..")
        val buildCore =
            tasks.register<BuildCore>("buildCore$name") {
                workspace.set(root)
                abis.set(android.defaultConfig.ndk.abiFilters)
                minSdk.set(variant.minSdk.apiLevel)
                ndk.set(sdkComponents.ndkDirectory.map { it.asFile.path })
                release.set(variant.buildType == "release")
                outputs.upToDateWhen { false }
            }
        variant.sources.jniLibs?.addGeneratedSourceDirectory(buildCore, BuildCore::libraries)
        val bindings =
            tasks.register<GenerateBindings>("generateBindings$name") {
                workspace.set(root)
                libraries.set(buildCore.flatMap(BuildCore::libraries))
            }
        variant.sources.kotlin?.addGeneratedSourceDirectory(bindings, GenerateBindings::sources)
    }
}

dependencies {
    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.activity.compose)
    implementation(platform(libs.compose.bom))
    implementation(libs.compose.material3)
    implementation(libs.compose.ui.tooling.preview)
    implementation(libs.lifecycle.runtime.compose)
    implementation(libs.coroutines.android)
    // Saves the recovery words in a password manager.
    implementation(libs.credentials)
    // The camera, to read the code of another device.
    implementation(libs.camera.camera2)
    implementation(libs.camera.lifecycle)
    implementation(libs.camera.view)
    implementation(libs.zxing.core)
    // Calls the Rust core.
    implementation(libs.jna) { artifact { type = "aar" } }
    debugImplementation(libs.compose.ui.tooling)
    // Compose rules for ktlint (naming, modifiers, state…).
    ktlintRuleset(libs.compose.rules.ktlint)
    testImplementation(libs.junit)
}
