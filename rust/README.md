# tauscript in Rust

A port of the Python tool in the parent directory, as one self-contained program. The `.tas` language, the commands and their text output are the same.

```
cargo build --release
target/release/tas --game PATH decompile Car_TA.SetLoadout -o SetLoadout.tas
target/release/tas --game PATH compile SetLoadout.tas -o patched/
```

`gfx.py` is now `tas gfx list|extract|replace`. Run `tas --help` for the rest.

## Differences from the Python version

- **Blocks load when needed.** Export data is decompressed one 128 KiB zlib block at a time, on first use.
- **Saving reuses compressed data.** Only blocks that changed are compressed again, so a patched file has the same contents as Python's but different compressed bytes. `--level 1-9` sets the zlib level (default 9).
- **Natives are cached.** Finding the native functions means reading every function in the game, so the list is kept in the user cache folder until a package's size, time or summary changes. `TAUSCRIPT_CACHE` moves the folder and `--no-cache` turns it off.
- **Work runs in parallel.** `verify`, `decompile --package` and `opcodes` use every CPU. `--jobs N` limits this.
- **Operands are printed once.** The Python decompiler prints a node's operands again for each candidate text, which grows exponentially in nested code.
- **Some input is handled more strictly or exactly.** A `.tas` file without any blocks is an error, signalling NaNs keep their bits, and characters outside the Basic Multilingual Plane survive in `u"..."` strings.

## Tests

The tests need Python 3 with `cryptography`. They generate synthetic packages, so no game files are used.

```
python3 tests/difftest.py --seeds 1,2,3
```

This runs every script command in both versions on random bytecode and random source edits, and compares the results. To check a real installation, run `tas verify` on each script package and compare with `docs/verify_results.txt`.
