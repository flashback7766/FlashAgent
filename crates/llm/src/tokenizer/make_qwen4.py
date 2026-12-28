"""Repack Qwen4 GGUF v3 metadata into little-endian BPE tables. No weights needed."""
import hashlib
import struct
import sys
from pathlib import Path


def extract(file):
    def read(fmt):
        return struct.unpack("<" + fmt, file.read(struct.calcsize("<" + fmt)))[0]

    def value(kind):
        if kind == 8:
            return file.read(read("Q")).decode()
        if kind == 9:
            item = read("I")
            return [value(item) for _ in range(read("Q"))]
        return read("BbHhIif?xxQqd"[kind])

    assert file.read(8) == b"GGUF\x03\0\0\0"
    file.seek(16)
    fields = {}
    for _ in range(read("Q")):
        name = value(8)
        fields[name] = value(read("I"))
    assert fields["tokenizer.ggml.pre"] == "qwen4"
    return (fields["tokenizer.ggml." + k] for k in ("tokens", "token_type", "merges"))


def pack(tokens, types, merges):
    ids = {token: i for i, token in enumerate(tokens)}
    assert len(tokens) == len(ids) == len(types) == 248320 and len(merges) == 247587
    visible = set(range(33, 127)) | set(range(161, 173)) | set(range(174, 256))
    extra = iter(range(256, 512))
    data = bytearray()
    for b in range(256):
        data.extend(struct.pack("<I", ids[chr(b if b in visible else next(extra))]))
    special = [(i, s.encode()) for i, s in enumerate(tokens) if types[i] in (2, 3, 4)]
    data.extend(struct.pack("<I", len(special)))
    for i, s in sorted(special, key=lambda pair: -len(pair[1])):
        assert s.startswith(b"<") and not any(c.isspace() for c in s.decode())
        data.extend(struct.pack("<IB", i, len(s)) + s)
    for pair in merges:
        left, right = pair.split(" ")
        for token in (left, right, left + right):
            data.extend(ids[token].to_bytes(3, "little"))
    return data


if __name__ == "__main__":
    with open(sys.argv[1], "rb") as f:
        data = pack(*extract(f))
    print(hashlib.sha256(data).hexdigest())
    Path(__file__).with_name("qwen4.bpe").write_bytes(data)
