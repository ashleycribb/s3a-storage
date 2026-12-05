# Seal refuses a plain-text manifest larger than one tile

`seal_buffer_v2_signed` used to copy the manifest into a fixed 131,072-byte tile and panic when the text was longer than the 130,560-byte payload. It now returns `std::io::Error` with kind `InvalidData` and a message that starts `Cannot seal archive:` and names the manifest size and the 130,560-byte limit.

The on-disk format is unchanged. A manifest of exactly 130,560 bytes still seals. Callers that hit the limit get the error instead of a crash; `s3a-cli seal` prints it and exits 1. Nothing is written to the output path.
