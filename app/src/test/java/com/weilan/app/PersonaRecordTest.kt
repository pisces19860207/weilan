// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
// 本文件：人物列表项（PersonaRecord）解析的 JVM 单测，不依赖 Android 运行时。
package com.weilan.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test

class PersonaRecordTest {
    private val recordJson =
        """{"persona_id":"p_mxzpxcfd","name":"Tester","content_hash":"abc","created_at":"2026-12-23T05:54:49Z","updated_at":"2026-12-23T05:54:49Z","persona":{"card":{"identity":{"age":20,"name":"Tester"},"role_type":"player","schema_version":1},"persona_id":"p_mxzpxcfd","schema_version":1}}"""

    @Test fun ageComesFromPersonaCardIdentity() {
        val record = JJson.parse(recordJson) as J.O
        assertEquals(20L, personaAgeOf(record))
    }

    @Test fun draftJsonIsPersonaRootNotRecord() {
        val record = JJson.parse(recordJson) as J.O
        val draft = JJson.parse(personaDraftJson(record)) as J.O
        assertEquals("p_mxzpxcfd", draft.str("persona_id"))
        assertNotNull(draft.obj("card"))
        assertNull(draft["persona"])
    }

    @Test fun barePersonaJsonStillWorks() {
        val persona = JJson.parse("""{"persona_id":"p1","card":{"identity":{"age":31,"name":"A"},"role_type":"player","schema_version":1}}""") as J.O
        assertEquals(31L, personaAgeOf(persona))
        assertEquals(persona.json(), personaDraftJson(persona))
    }
}