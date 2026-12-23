// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
// 微澜（Weilan / ZG Kernel）第一方代码
// 本文件：app 模块构建脚本——Compose 编译、Rust FFI 交叉编译、16KB 页对齐与许可文本随包装配。
import org.gradle.api.tasks.Exec
import org.gradle.api.tasks.Sync

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

val ndkVersionValue = "27.2.12479018"
val sdkRoot = System.getenv("ANDROID_HOME") ?: System.getenv("ANDROID_SDK_ROOT") ?: "C:/Users/guoli/AppData/Local/Android/Sdk"
val ndkDir = file("$sdkRoot/ndk/$ndkVersionValue")
val rustWorkspace = rootProject.file("rust")
val cargoTargetDir = layout.buildDirectory.dir("rust-target").get().asFile
val generatedJniDir = layout.buildDirectory.dir("generated/jniLibs").get().asFile
val generatedLicenseAssetsDir = layout.buildDirectory.dir("generated/licenseAssets").get().asFile
val androidApiLevel = 28
val hostTag = if (System.getProperty("os.name").lowercase().contains("windows")) "windows-x86_64" else if (System.getProperty("os.name").lowercase().contains("mac")) "darwin-x86_64" else "linux-x86_64"
val clangSuffix = if (System.getProperty("os.name").lowercase().contains("windows")) ".cmd" else ""

android {
    namespace = "com.weilan.app"
    compileSdk {
        version = release(37)
    }
    defaultConfig {
        applicationId = "com.weilan.app"
        minSdk = androidApiLevel
        targetSdk = 37
        versionCode = 1
        versionName = "0.1.0"
        ndk {
            abiFilters += listOf("arm64-v8a")
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_11
        targetCompatibility = JavaVersion.VERSION_11
    }
    signingConfigs {
        // 正式签名：与主仓、终端仓同一把 release 钥匙（不同 applicationId 可以共用）。
        // CI 用环境变量；本机回退到 ~/.zhengdao-keys/zhengdao-release.jks。密码不写进仓库。
        create("release") {
            val home = System.getProperty("user.home")
            storeFile = file(
                System.getenv("ZHENGDAO_KEYSTORE_FILE")
                    ?: "$home/.zhengdao-keys/zhengdao-release.jks",
            )
            storePassword = System.getenv("ZHENGDAO_KEYSTORE_PASSWORD") ?: ""
            keyAlias = System.getenv("ZHENGDAO_KEY_ALIAS") ?: "zhengdao"
            keyPassword = System.getenv("ZHENGDAO_KEY_PASSWORD") ?: ""
        }
    }
    buildTypes {
        release {
            signingConfig = signingConfigs.getByName("release")
        }
    }
    buildFeatures {
        compose = true
    }
    sourceSets["main"].jniLibs.srcDir(generatedJniDir)
    sourceSets["main"].assets.srcDir(generatedLicenseAssetsDir)
    testOptions {
        unitTests.isReturnDefaultValues = true
    }
}

val cargoBuildAndroid by tasks.registering(Exec::class) {
    description = "用 NDK 交叉编译 world-ffi Android arm64 .so（离线）"
    workingDir = rustWorkspace
    commandLine(
        "cargo", "build", "--offline", "-p", "world-ffi",
        "--target", "aarch64-linux-android", "--release"
    )
    environment("CARGO_TARGET_DIR", cargoTargetDir.absolutePath)
    environment(
        "CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER",
        "$ndkDir/toolchains/llvm/prebuilt/$hostTag/bin/aarch64-linux-android${androidApiLevel}-clang$clangSuffix"
    )
    environment("CC_aarch64_linux_android", "$ndkDir/toolchains/llvm/prebuilt/$hostTag/bin/aarch64-linux-android${androidApiLevel}-clang$clangSuffix")
    environment("AR_aarch64_linux_android", "$ndkDir/toolchains/llvm/prebuilt/$hostTag/bin/llvm-ar")
    // Android 15+ 真机要求 16 KB 页对齐（NDK 27 / Android 17 检查）
    environment("RUSTFLAGS", "-C link-arg=-Wl,-z,max-page-size=16384 -C link-arg=-Wl,-z,common-page-size=16384")
    onlyIf { rustWorkspace.resolve("Cargo.toml").isFile }
}

val syncNativeLib by tasks.registering(Sync::class) {
    dependsOn(cargoBuildAndroid)
    from(file("$cargoTargetDir/aarch64-linux-android/release/libworld_ffi.so"))
    into(file("$generatedJniDir/arm64-v8a"))
}

val syncLicenseAssets by tasks.registering(Sync::class) {
    description = "把第一方许可与第三方许可正文同步进 APK assets/licenses"
    from(rootProject.file("LICENSE")) {
        rename { "LICENSE-weilan.txt" }
    }
    from(rootProject.file("THIRD-PARTY-LICENSES.md"))
    from(rootProject.file("licenses")) {
        include("*.txt")
    }
    into(file("$generatedLicenseAssetsDir/licenses"))
}

tasks.named("preBuild") {
    dependsOn(syncNativeLib, syncLicenseAssets)
}

dependencies {
    implementation(platform("androidx.compose:compose-bom:2026.09.00"))
    implementation("androidx.core:core-ktx:1.19.1")
    implementation("androidx.activity:activity-compose:1.13.0")
    implementation("androidx.lifecycle:lifecycle-runtime-ktx:2.11.0")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.ui:ui-graphics")
    implementation("androidx.compose.ui:ui-tooling-preview")
    implementation("androidx.compose.material3:material3")
    debugImplementation("androidx.compose.ui:ui-tooling")
    testImplementation("junit:junit:4.13.2")
}

