# Bytecode

This document describes the UnrealScript bytecode format used by Rocket League and how it differs from stock Unreal Engine 3. The token layouts are defined in [`opcodes.py`](../opcodes.py), and the decoder and encoder are in [`bytecode.py`](../bytecode.py). The complete opcode reference, with usage counts from the shipped game, is [opcode_map.md](opcode_map.md).

## Structure

A function's bytecode is a sequence of statements, and each statement is an expression tree written in prefix order. Every node starts with a one-byte opcode, followed by its operands, which may themselves be expressions. The sequence ends with the `EndOfScript` token, `0x4C`.

The opcode byte falls into one of three ranges:

| Range | Meaning |
|---|---|
| `0x00`–`0x6F` | Expression tokens, such as variables, constants, control flow and calls |
| `0x70`–`0x7F` | Extended native call. The next byte completes the index: `((op & 0x0F) << 8) \| next` |
| `0x80`–`0xFF` | Native call. The opcode is the native function index |

A native call is followed by its arguments as expressions, terminated by `EndFunctionParms` (`0x16`). Native indices up to `0xFFF` can be encoded this way. Native functions with an index include all the operators (`+`, `==`, `$` and so on) and many engine intrinsics. tauscript identifies each native by finding the function export that declares that index.

## Operand types

Every token has a fixed operand layout. These are the letters used in `opcodes.py`:

| Letter | Operand | Size on disk |
|---|---|---|
| `E` | Expression | variable |
| `R` | Object reference | 4 bytes (8 in memory) |
| `N` | Name reference: name table index and number | 8 bytes |
| `B` | Byte | 1 byte |
| `W` | Raw u16 | 2 bytes |
| `S` | Skip size: memory size of a following span | 2 bytes |
| `J` | Jump target: absolute memory offset | 2 bytes |
| `I` | i32 | 4 bytes |
| `F` | f32 | 4 bytes |
| `Q` | i64 | 8 bytes |
| `Z` | Latin-1 string, zero-terminated | variable |
| `U` | UTF-16LE string, zero-terminated | variable |
| `P` | Expressions until `EndFunctionParms` (`0x16`) | variable |
| `T` | Literal `0x16` | 1 byte |
| `V` | Literal `0x15` (`EndParmValue`) | 1 byte |
| `C` | Case: a `J` target, then an expression unless the target is `0xFFFF` (default case) | variable |
| `L` | Label table: `(name, u32 offset)` entries until an offset of `0xFFFF` | variable |
| `D` | Dynamic-array sub-operation byte, followed by that sub-operation's layout | variable |

## Memory and disk offsets

An object reference takes 4 bytes in the package file and 8 bytes once loaded, because the engine replaces each reference with a 64-bit pointer. Every other operand is the same size in both forms. As a result, each function has two sizes, stored in its export:

- **Disk size:** the number of bytes stored in the package.
- **Memory size:** the size after loading, which adds 4 bytes for every object reference.

For example, `Car_TA.SetLoadout` is 186 bytes on disk and 242 bytes in memory. The difference of 56 bytes means the function contains 14 object references.

Jump targets (`J`) and skip sizes (`S`) are measured in memory offsets, not disk offsets. The decoder tracks both offsets for every node, and the encoder recomputes both. Labels in decompiled code are named after the memory offset they mark, so `L_0040` is memory offset `0x40`.

## Rocket League changes

Rocket League's token table matches stock Unreal Engine 3 for most tokens, but the two diverge in three ways.

### Moved tokens

| Token | Rocket League | Stock UE3 |
|---|---|---|
| `LocalVariable` | `0x2B` | `0x00` |
| `LocalOutVariable` | `0x46` | `0x48` |
| `DefaultParmValue` | `0x47` | `0x49` |
| `EmptyParmValue` | `0x48` | `0x4A` |
| `InstanceDelegate` | `0x49` | `0x4B` |
| `InterfaceContext` | `0x4A` | `0x51` |
| `InterfaceCast` | `0x4B` | `0x52` |
| `EndOfScript` | `0x4C` | `0x53` |

### Changed layouts

**`Context` (`0x19`) and `ClassContext` (`0x12`)** have an extra leading flag byte. The full layout is `u8 flag, expr object, u16 skip, objref field, u8, expr member`. A flag of 1 marks a safe access, which the decompiler prints as `obj?.Field`. The `field` reference names the accessed property when the member is read. It is 0 when the member is written or when it is a variable captured by a closure.

**`StructMember` (`0x35`)** is `objref member, objref struct, u8, u8, expr`. The second byte is 1 when the member is written, as an assignment target or an `out` argument.

### Added tokens

| Token | Opcode | Purpose |
|---|---|---|
| `ForEachRef` | `0x4D` | Iterates over an array by reference |
| `EventAddOnce` | `0x50` | Subscribes to a multicast event. Believed to be a one-shot subscription |
| `EventRemove` | `0x51` | Unsubscribes from a multicast event (`-=`) |
| `EventAdd` | `0x52` | Subscribes to a multicast event (`+=`) |
| `StructInit` | `0x54` | Struct literal: initializer statements up to `0x16`, then the temporary variable |
| `StrLen` | `0x55` | String length |
| `NoneCoalesce` | `0x56` | `a ?? b`: temporary local, `a`, skip, `b` |
| `DynArray` | `0x57` | All dynamic-array operations, selected by a sub-operation byte |
| `TempResult` | `0x58` | Stores a call result in a temporary so an array operation can apply to it |
| `QWordConst` | `0x59` | Unsigned 64-bit literal |
| `ObjectInit` | `0x5A` | `new` with an initializer block: temporary, `new` expression, skip, statements up to `0x16` |
| `LocalDecl` | `0x5B` | Inline local declaration: initializer (or `Nothing`), then the variable |
| `StructSerialize` | `0x5C` | Converts a struct to a string |
| `StateStub` | `0x5D` | Class-level stub for a function that exists only in states |
| `RValue` | `0x5E` | Wraps a member-access chain through an object when its value is read (see below) |
| `SQWordConst` | `0x60` | Signed 64-bit literal |

### The RValue wrapper

When code reads a value through an object, as in `Loadout.Products` where `Loadout` is an object, Rocket League's compiler wraps the whole access chain in `RValue` (`0x5E`). Writes, and reads of variables captured by a closure, are not wrapped. The tauscript compiler adds the wrapper in the same places, so ordinary source compiles to the same bytes as the game's. In source, `rv(x)` forces the wrapper and `raw(x)` suppresses it, for the rare cases where the game's own code differs from the rule.

### Dynamic arrays

Stock Unreal Engine 3 gives each dynamic-array operation its own token. Rocket League moves all of them under token `0x57`, followed by a sub-operation byte:

| Sub-op | Name | Layout |
|---|---|---|
| `0x00` | `Element` | `u8, expr index, expr array` |
| `0x01` | `Length` | `expr array` |
| `0x02` | `Insert` | `expr array, args` |
| `0x03` | `Remove` | `expr array, args` |
| `0x04` | `Find` | `expr array, u8, skip, args` |
| `0x05` | `FindStruct` | `expr array, u8, skip, args` |
| `0x07` | `AddItem` | `expr array, skip, args` |
| `0x08` | `RemoveItem` | `expr array, skip, args` |
| `0x09` | `InsertItem` | `expr array, skip, args` |
| `0x0A` | `Iterator` | `expr, expr, expr, jump` |
| `0x0E` | `Sort` | `expr array, skip, args` |
| `0x28` | `Literal` | `expr, u16, args, expr` |

The other 25 sub-operations have known layouts but no confirmed meaning. They are named by number, such as `Op20`. [opcode_map.md](opcode_map.md#0x57-dynamic-array-sub-ops) lists all 37.

### Primitive casts

Casts between primitive types use `PrimitiveCast` (`0x38`) followed by a cast code byte. Rocket League adds codes for `qword`, `sqword`, struct and `UniqueNetId` conversions. The full table is in [opcode_map.md](opcode_map.md#0x38-primitive-casts).

## Skip sizes

Several tokens hold a skip size that lets the engine jump over an operand without evaluating it, for example when the object in a `Context` is `None`. The value is always a memory size and depends on the token:

| Token | Skip value |
|---|---|
| `Context`, `ClassContext` | Memory size of the member expression |
| `Conditional` (`0x45`) | Memory size of the branch that follows the skip |
| `Skip` (`0x18`) | Memory size of the operand, plus one |
| All others | Memory size of the rest of the node after the skip field |

The compiler computes all skip sizes automatically.

## Control flow

| Token | Layout | Source form |
|---|---|---|
| `Jump` (`0x06`) | `u16 target` | `goto L_xxxx;` |
| `JumpIfNot` (`0x07`) | `u16 target, expr condition` | `ifnot (cond) goto L_xxxx;` |
| `Switch` (`0x05`) | `objref, u8, expr` | Fallback form |
| `Case` (`0x0A`) | `u16 next, expr value` (no value when `next` is `0xFFFF`) | `case (value) next L_xxxx;` and `case default;` |
| `Iterator` (`0x2F`) | `expr, u16 end` | `foreach expr until L_xxxx;` |
| `IteratorNext` (`0x31`) | | `iternext;` |
| `IteratorPop` (`0x30`) | | `iterpop;` |
| `Return` (`0x04`) | `expr` (`Nothing` for a bare return) | `return x;` and `return;` |
| `ReturnNothing` (`0x3A`) | `objref` | `return implicit;` |

Structured statements such as `if`, `while` and `for` don't exist in the bytecode. They compile to `JumpIfNot` and `Jump`, so the decompiler prints them as labels and gotos. This keeps every jump explicit, so the output always round-trips.

## Integer literals

The game's compiler picks the smallest encoding for an integer constant, and tauscript does the same:

| Value | Token |
|---|---|
| 0 | `IntZero` (`0x25`) |
| 1 | `IntOne` (`0x26`) |
| 2–255 | `IntConstByte` (`0x2C`) |
| Anything else | `IntConst` (`0x1D`) |

When the game's code uses a wider encoding than necessary, the source shows it with a suffix: `5i` for `IntConst` and `5b` for `ByteConst`.
