# Qwen4 byte BPE

For model IDs containing `qwen4` (ASCII case-insensitive), the client uses
the vocabulary and merge order from the Qwen4 35B A3B GGUF tokenizer.
No model weights are packaged. Other tokenizers keep their existing routing.
Run `python make_qwen4.py /path/to/first-shard.gguf` to regenerate the table.
The Qwen4 and Swift IQ3_XXS files used in testing share this vocabulary.
The packed data SHA-256 is `acffde0ad972cbb4c7cdd39c46bdc620b3915ca16348f0a666a931ba59b27fbb`.

The fixtures are synthetic text and reference IDs from FlashInference's
`flashmoe tokenize` command. Counts for visible text can differ from generation
statistics because servers apply templates and can generate hidden tokens.
Reported server usage remains authoritative for completed requests.

Vocabulary source: [Qwen4](https://huggingface.co/Qwen/Qwen4-35B-A3B),
repacked from the GGUF metadata. See LICENSE-APACHE for the data license.
