# Package format

Rocket League runs on Unreal Engine 3. Its game code and content ship as cooked packages (`.upk` files) in `TAGame/CookedPCConsole`. This document describes those packages as tauscript reads and writes them. All values are little-endian. The code is in [`upk.py`](../upk.py) and [`model.py`](../model.py).

| Property | Value |
|---|---|
| File version | 868 |
| Licensee version | 34 |
| Engine version | 10897 |
| Cooker version | 136 |
| Compression | zlib, in chunks |
| Header encryption | AES-256-ECB (see [Encryption](#encryption)) |

## Overview

A package file has four regions:

1. **Package summary.** A plain-text header that starts at offset 0.
2. **Encrypted header.** Starts at `NameOffset`. It holds the name, import and export tables, the rest of the table data and the compressed chunk table.
3. **Garbage block.** `GarbageSize` bytes that pad the header out to `TotalHeaderSize`. The game ignores their contents.
4. **Compressed chunks.** The export data (the serialized objects), compressed with zlib.

To read a package, tauscript builds one uncompressed buffer that matches the layout the engine works with. The summary is copied in as is and the decrypted header is placed at `NameOffset`. Each compressed chunk is then decompressed to its uncompressed offset. Every table offset in the summary, and every export's `SerialOffset`, is an offset into this buffer, not into the file.

## Package summary

The summary fields in file order:

| Field | Type | Notes |
|---|---|---|
| `Tag` | u32 | `0x9E2A83C1` |
| `FileVersion` | u16 | 868 |
| `LicenseeVersion` | u16 | 34 |
| `TotalHeaderSize` | i32 | Size of the summary, encrypted header and garbage block combined |
| `FolderName` | FString | |
| `PackageFlags` | u32 | |
| `NameCount`, `NameOffset` | i32, i32 | |
| `ExportCount`, `ExportOffset` | i32, i32 | |
| `ImportCount`, `ImportOffset` | i32, i32 | |
| `DependsOffset` | i32 | |
| `ImportExportGuidsOffset`, `ImportGuidsCount`, `ExportGuidsCount` | i32, i32, i32 | |
| `ThumbnailTableOffset` | i32 | |
| `Guid` | 16 bytes | |
| `Generations` | i32 count, then `(ExportCount, NameCount, NetObjectCount)` as three i32s each | |
| `EngineVersion` | i32 | 10897 |
| `CookerVersion` | i32 | 136 |
| `CompressionFlags` | u32 | 1 (zlib) |
| `CompressedChunks` | i32 count, 16 bytes each | Empty. Rocket League keeps its chunk table in the encrypted header instead |
| Unknown | u32 | |
| `AdditionalPackagesToCook` | i32 count, then FStrings | |
| `TextureAllocations` | i32 count, then per entry a 20-byte header, an i32 count and that many i32 indices | |
| `GarbageSize` | i32 | Added by Rocket League |
| `CompressedChunkInfoOffset` | i32 | Added by Rocket League. Offset of the chunk table, relative to `NameOffset` |
| `LastBlockSize` | i32 | Added by Rocket League |

The last three fields don't exist in stock Unreal Engine 3.

### Strings and names

An **FString** is an i32 length followed by the characters. A positive length means Latin-1 bytes, including the terminating zero. A negative length means `-length` UTF-16LE code units, including the terminating zero. A length of zero is an empty string.

A **name reference** is two i32 values: an index into the name table and a number. Number 0 means the plain name. A number `n` greater than 0 means the name with the suffix `_<n-1>`, so `('Foo', 3)` reads as `Foo_2`. This is the standard Unreal Engine 3 encoding.

## Encryption

The encrypted region starts at `NameOffset` and ends where the garbage block starts. Its length is rounded up to a multiple of 16 bytes:

```
EncryptedSize = (TotalHeaderSize - GarbageSize - NameOffset + 15) & ~15
```

The region is encrypted with AES-256 in ECB mode, with no padding and no IV. The key is in [`keys.py`](../keys.py). Because ECB encrypts each 16-byte block independently, any block can be decrypted on its own.

The rounding means the last encrypted block takes in up to 15 bytes of the garbage block. When tauscript writes a package, it keeps those bytes and the rest of the garbage block unchanged, and only the length of the encrypted region moves.

## Compressed chunk table

The chunk table is inside the decrypted header at `CompressedChunkInfoOffset`. It starts with an i32 count, followed by one entry per chunk:

| Field | Type |
|---|---|
| `UncompressedOffset` | i64 |
| `UncompressedSize` | i32 |
| `CompressedOffset` | i64 |
| `CompressedSize` | i32 |
| Extra | 12 bytes, zero in every script package |

Script packages use 36-byte entries. Some other packages use 24-byte entries without the extra field. tauscript detects the entry size by checking which one makes the table end exactly at the garbage block and gives a consistent set of chunks.

### Chunk format

Each compressed chunk is a small container of zlib blocks:

| Field | Type | Notes |
|---|---|---|
| `Tag` | u32 | `0x9E2A83C1` |
| `BlockSize` | u32 | `0x20000` (128 KiB) |
| `CompressedSize` | u32 | Total of all compressed blocks |
| `UncompressedSize` | u32 | Total of all uncompressed blocks |
| Block sizes | `(u32 compressed, u32 uncompressed)` per block | Repeated until the uncompressed sizes add up to `UncompressedSize` |
| Block data | zlib streams | One per block, in order |

## Name table

`NameCount` entries starting at `NameOffset`. Each entry is an FString followed by 64-bit name flags.

## Import table

`ImportCount` entries starting at `ImportOffset`. Each entry is 28 bytes:

| Field | Type |
|---|---|
| `ClassPackage` | name reference |
| `ClassName` | name reference |
| `Outer` | i32 object reference |
| `ObjectName` | name reference |

## Export table

`ExportCount` entries starting at `ExportOffset`:

| Field | Type |
|---|---|
| `Class` | i32 object reference (0 means the export is a class) |
| `Super` | i32 object reference |
| `Outer` | i32 object reference |
| `ObjectName` | name reference |
| `Archetype` | i32 object reference |
| `ObjectFlags` | u64 |
| `SerialSize` | i32 |
| `SerialOffset` | i64 |
| `ExportFlags` | u32 |
| `NetObjectCount` | i32 count, then that many i32 values |
| `PackageGuid` | 16 bytes |
| `PackageFlags` | u32 |

`SerialOffset` and `SerialSize` locate the export's data in the uncompressed buffer.

### Object references

An object reference is an i32 that is local to the package:

| Value | Meaning |
|---|---|
| `n > 0` | Export `n - 1` |
| `n < 0` | Import `-n - 1` |
| `0` | None |

An object's full path is built by following its `Outer` references, as in `Car_TA.SetLoadout` or `Engine.Actor.GetPhysicsName`. tauscript loads all nine script packages together and resolves imports by path, so a reference in TAGame to an Engine function resolves to that function's export in `Engine.upk`.

## Script packages

The game's UnrealScript code is spread over nine packages. tauscript loads them in this order:

| Package | Contents |
|---|---|
| `Core` | Base `Object` class, operators, primitive natives |
| `Engine` | Unreal Engine 3 gameplay framework |
| `GFxUI` | Scaleform UI bindings |
| `AkAudio` | Wwise audio |
| `IpDrv` | Networking and online interfaces |
| `OnlineSubsystemEOS` | Epic Online Services |
| `OnlineSubsystemSteamworks` | Steam |
| `ProjectX` | Psyonix's shared framework |
| `TAGame` | Rocket League game code |

## Function and state exports

Functions and states are serialized as structs. Each export's data starts with the object header, and the struct fields follow at offset 12:

| Field | Type | Notes |
|---|---|---|
| `Next` | i32 object reference | Next field in the owner's child list |
| `Super` | i32 object reference | |
| `ScriptText` | i32 object reference | |
| `Children` | i32 object reference | First child: a parameter, local variable or nested function |
| `CppText` | i32 object reference | |
| `Line` | i32 | |
| `TextPos` | i32 | |
| `ScriptMemorySize` | i32 | Size of the bytecode once loaded into memory |
| `ScriptDiskSize` | i32 | Size of the bytecode stored in the file |
| Script | `ScriptDiskSize` bytes | The bytecode |

Functions continue after the bytecode:

| Field | Type | Notes |
|---|---|---|
| `NativeIndex` | u16 | Non-zero for natives called by index |
| `OperatorPrecedence` | u8 | |
| `FunctionFlags` | u64 | |
| `RepOffset` | u16 | Present only when the function has the `Net` flag (`0x40`) |
| `FriendlyName` | name reference | The operator symbol for operator functions, such as `+` or `==` |

The two script sizes differ because object references take 4 bytes on disk and 8 bytes in memory. See [bytecode.md](bytecode.md#memory-and-disk-offsets).

A function's parameters and local variables are property exports in its `Children` list, linked through their `Next` fields. tauscript tells them apart by their property flags: `Parm` (`0x80`), `OutParm` (`0x100`), `OptionalParm` (`0x10`) and `ReturnParm` (`0x400`).

## How tauscript writes a package

[`upk.save_package`](../upk.py) writes a new package from a loaded one and a set of replacement export blobs:

1. New names are inserted at the end of the name table and new imports at the end of the import table. Every table after them moves by the added size.
2. The summary is updated: `NameCount`, `ImportCount`, every table offset that moved, `CompressedChunkInfoOffset`, the name count of the last generation, and `TotalHeaderSize`.
3. Every export's `SerialOffset` is moved by the size added to the header.
4. A replacement blob that fits in its export's existing space is written in place. A larger blob goes at the end of the last chunk's uncompressed data, which grows that chunk.
5. Chunks that contain changed data, or whose size changed, are recompressed with the block size they had before. All other chunks are copied byte for byte.
6. The chunk table is rebuilt with the new compressed offsets and sizes.
7. The header is encrypted again with the same key. The garbage block keeps its size and contents.

Moving export data is safe because no export holds an absolute file offset that the engine uses for seeking. This was checked by scanning 144 MB of non-script export data. Rocket League's inline bulk-data offset fields hold values the engine doesn't use for seeking.

With no replacements and no new names or imports, the output is byte-identical to the input.
