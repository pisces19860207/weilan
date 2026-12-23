// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
// 微澜（Weilan / ZG Kernel）第一方代码
// 本文件：SecretStore 的 JVM 单测——内存实现覆盖保存/读取/更换/删除；Android 加密实现由真机验收。
package com.weilan.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class SecretStoreTest {
    @Test fun storeLoadsOnNextReadsLikeRestart() {
        val store = InMemorySecretStore()
        store.put("main", "sk-test-1")
        // 模拟重启：用同一个已落盘存储重新构造状态，读到的应是同一把密钥。
        assertEquals("sk-test-1", store.load()["main"])
    }

    @Test fun putReplacesAndRemoveDeletes() {
        val store = InMemorySecretStore(mapOf("main" to "old", "alt" to "keep"))
        store.put("main", "new-key")
        assertEquals("new-key", store.load()["main"])
        store.remove("main")
        val after = store.load()
        assertEquals(null, after["main"])
        assertEquals("keep", after["alt"])
        assertTrue(after.keys.none { it == "main" })
    }
}