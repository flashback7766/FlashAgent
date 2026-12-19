package dev.flashagent.mobile

import java.io.File
import java.nio.file.Files
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class PhoneFilesTest {
    @get:Rule val tmp = TemporaryFolder()

    @Test
    fun importsMakeIndependentCopies() {
        val root = tmp.newFolder("project")
        val original = importCopy(root, "../test.txt", "one")
        val copy = importCopy(root, "test.txt", "two")
        assertEquals("test.txt", original)
        assertNotEquals(original, copy)
        assertEquals("one", workspaceFile(root, original).readText())
        assertEquals("two", workspaceFile(root, copy).readText())
    }

    @Test
    fun exportsDoNotFollowSymlinks() {
        val root = tmp.newFolder("project")
        val other = tmp.newFile("other.txt")
        Files.createSymbolicLink(File(root, "link").toPath(), other.toPath())
        assertTrue(runCatching { workspaceFile(root, "link") }.isFailure)
        assertTrue(runCatching { workspaceFile(root, "../other.txt") }.isFailure)
    }
}
