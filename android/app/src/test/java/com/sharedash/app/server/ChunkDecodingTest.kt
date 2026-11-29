package com.sharedash.app.server

import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.util.zip.DataFormatException
import java.util.zip.DeflaterOutputStream
import org.junit.Assert.*
import org.junit.Test

class ChunkDecodingTest {
    private val original = ByteArray(1024 * 1024) { (it % 32).toByte() }
    private val encoded = ByteArrayOutputStream().also { bytes ->
        DeflaterOutputStream(bytes).use { it.write(original) }
    }.toByteArray()

    @Test fun decodesOnlyTheDeclaredBody() {
        val stream = ByteArrayInputStream(encoded + 73.toByte())
        val output = ByteArray(1024)
        val result = ByteArrayOutputStream()
        inflateChunk(stream, encoded.size, original.size, output) { result.write(output, 0, it) }
        assertArrayEquals(original, result.toByteArray())
        assertEquals(73, stream.read())
    }

    @Test fun rejectsTruncationTrailingBytesAndIncorrectDecodedSizes() {
        for ((data, length) in listOf(
            encoded.copyOf(encoded.size - 2) to original.size,
            (encoded + 0.toByte()) to original.size,
            encoded to original.size - 1,
            encoded to original.size + 1
        )) {
            var written = 0
            assertThrows(DataFormatException::class.java) {
                inflateChunk(data.inputStream(), data.size, length, ByteArray(4096)) { written += it }
            }
            assertTrue(written <= length)
        }
    }
}
