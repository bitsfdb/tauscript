# Rocket League UnrealScript opcode map

Engine: UE3 build 868 / licensee 34 / EngineVersion 10897. Generated from the installed packages; 29738 functions/states decoded.

## Encoding

- **tokens**: 0x00-0x6F
- **extended_native**: 0x70-0x7F + u8 => index ((op&0xF)<<8)|u8
- **native**: 0x80-0xFF => native index = op
- **end_of_script**: 0x4C
- **objref_disk_bytes**: 4
- **objref_mem_bytes**: 8
- **jump_targets**: memory offsets (objrefs count 8)

## Expression tokens (0x00-0x6F)

| Op | Name | Operands | Stock UE3 | Uses | Notes |
|---|---|---|---|---|---|
| 0x00 | *(unused)* | | | 0 | not emitted by any shipped function |
| 0x01 | InstanceVariable | objref | 0x01 | 87141 |  |
| 0x02 | DefaultVariable | objref | 0x02 | 2857 |  |
| 0x03 | StateVariable | objref | 0x03 | 97 |  |
| 0x04 | Return | expr | 0x04 | 38415 |  |
| 0x05 | Switch | objref, u8, expr | 0x05 | 290 |  |
| 0x06 | Jump | u16 target | 0x06 | 5140 |  |
| 0x07 | JumpIfNot | u16 target, expr | 0x07 | 19626 |  |
| 0x08 | Stop |  | 0x08 | 213 |  |
| 0x09 | Assert | u16, u8, expr | 0x09 | 293 |  |
| 0x0A | Case | u16 next [expr] | 0x0A | 1487 |  |
| 0x0B | Nothing |  | 0x0B | 31398 |  |
| 0x0C | LabelTable | labels | 0x0C | 7 |  |
| 0x0D | GotoLabel | expr | 0x0D | 2 |  |
| 0x0E | EatReturnValue | objref, expr | 0x0E | 537 |  |
| 0x0F | Let | expr, expr | 0x0F | 26741 |  |
| 0x10 | DynArrayElement | expr, expr | 0x10 | 0 | never emitted in shipped code - layout taken from stock UE3, unverified |
| 0x11 | New | expr, expr, expr, expr, expr | 0x11 | 1328 |  |
| 0x12 | ClassContext | u8, expr, u16 skip, objref, u8, expr | 0x12 | 6022 | same extra leading flag byte as Context |
| 0x13 | MetaCast | objref, expr | 0x13 | 28 |  |
| 0x14 | LetBool | expr, expr | 0x14 | 3822 |  |
| 0x15 | EndParmValue |  | 0x15 | 0 |  |
| 0x16 | EndFunctionParms |  | 0x16 | 0 |  |
| 0x17 | Self |  | 0x17 | 3394 |  |
| 0x18 | Skip | u16 skip, expr | 0x18 | 5204 |  |
| 0x19 | Context | u8, expr, u16 skip, objref, u8, expr | 0x19 | 55700 | RL adds a leading u8 flag (1 = printed as ?. safe access); R = field property on reads, 0 on writes/closure captures |
| 0x1A | ArrayElement | expr, expr | 0x1A | 761 |  |
| 0x1B | VirtualFunction | name, args..0x16 | 0x1B | 5002 |  |
| 0x1C | FinalFunction | objref, args..0x16 | 0x1C | 39447 |  |
| 0x1D | IntConst | i32 | 0x1D | 2253 |  |
| 0x1E | FloatConst | f32 | 0x1E | 2750 |  |
| 0x1F | StringConst | cstr | 0x1F | 10276 |  |
| 0x20 | ObjectConst | objref | 0x20 | 10545 |  |
| 0x21 | NameConst | name | 0x21 | 4569 |  |
| 0x22 | RotationConst | i32, i32, i32 | 0x22 | 54 |  |
| 0x23 | VectorConst | f32, f32, f32 | 0x23 | 246 |  |
| 0x24 | ByteConst | u8 | 0x24 | 4199 |  |
| 0x25 | IntZero |  | 0x25 | 5300 |  |
| 0x26 | IntOne |  | 0x26 | 1992 |  |
| 0x27 | True |  | 0x27 | 3508 |  |
| 0x28 | False |  | 0x28 | 4799 |  |
| 0x29 | NativeParm | objref | 0x29 | 5994 |  |
| 0x2A | NoObject |  | 0x2A | 8237 |  |
| 0x2B | LocalVariable | objref | 0x00 (moved) | 92360 |  |
| 0x2C | IntConstByte | u8 | 0x2C | 1410 |  |
| 0x2D | BoolVariable | expr | 0x2D | 11334 |  |
| 0x2E | DynamicCast | objref, expr | 0x2E | 3556 |  |
| 0x2F | Iterator | expr, u16 target | 0x2F | 342 |  |
| 0x30 | IteratorPop |  | 0x30 | 1947 |  |
| 0x31 | IteratorNext |  | 0x31 | 1862 |  |
| 0x32 | StructCmpEq | objref, expr, expr | 0x32 | 57 |  |
| 0x33 | StructCmpNe | objref, expr, expr | 0x33 | 33 |  |
| 0x34 | UnicodeStringConst | wstr | 0x34 | 4 |  |
| 0x35 | StructMember | objref, objref, u8, u8, expr | 0x35 | 16880 | second u8 is 1 when the member is written (assignment target / out arg) |
| 0x36 | *(unused)* | | | 0 | not emitted by any shipped function |
| 0x37 | GlobalFunction | name, args..0x16 | 0x37 | 44 |  |
| 0x38 | PrimitiveCast | u8, expr | 0x38 | 10792 |  |
| 0x39 | *(unused)* | | | 0 | not emitted by any shipped function |
| 0x3A | ReturnNothing | objref | 0x3A | 8127 |  |
| 0x3B | EqualEqual_DelDel | expr, expr, 0x16 | 0x3B | 7 |  |
| 0x3C | NotEqual_DelDel | expr, expr, 0x16 | 0x3C | 37 |  |
| 0x3D | EqualEqual_DelFunc | expr, expr, 0x16 | 0x3D | 0 | never emitted in shipped code - layout taken from stock UE3, unverified |
| 0x3E | NotEqual_DelFunc | expr, expr, 0x16 | 0x3E | 0 | never emitted in shipped code - layout taken from stock UE3, unverified |
| 0x3F | EmptyDelegate |  | 0x3F | 43 |  |
| 0x40 | *(unused)* | | | 0 | not emitted by any shipped function |
| 0x41 | *(unused)* | | | 0 | not emitted by any shipped function |
| 0x42 | DelegateFunction | u8, objref, name, args..0x16 | 0x42 | 1461 |  |
| 0x43 | DelegateProperty | name, objref | 0x43 | 4658 |  |
| 0x44 | LetDelegate | expr, expr | 0x44 | 439 |  |
| 0x45 | Conditional | expr, u16 skip, expr, u16 skip, expr | 0x45 | 949 |  |
| 0x46 | LocalOutVariable | objref | 0x48 (moved) | 4232 |  |
| 0x47 | DefaultParmValue | u16 skip, expr, 0x15 | 0x49 (moved) | 932 |  |
| 0x48 | EmptyParmValue |  | 0x4A (moved) | 12980 |  |
| 0x49 | InstanceDelegate | name | 0x4B (moved) | 2285 |  |
| 0x4A | InterfaceContext | expr | 0x51 (moved) | 815 |  |
| 0x4B | InterfaceCast | objref, expr | 0x52 (moved) | 368 |  |
| 0x4C | EndOfScript |  | 0x53 (moved) | 29738 |  |
| 0x4D | ForEachRef | u16 target, expr | RL-only | 3 | RL-only: foreach-by-reference wrapper around an array iterator |
| 0x4E | *(unused)* | | | 0 | not emitted by any shipped function |
| 0x4F | *(unused)* | | | 0 | not emitted by any shipped function |
| 0x50 | EventAddOnce | expr, expr | RL-only | 142 | RL-only: event subscribe variant (inferred: one-shot) |
| 0x51 | EventRemove | expr, expr | RL-only | 703 | RL-only: multicast event unsubscribe (-=) |
| 0x52 | EventAdd | expr, expr | RL-only | 1808 | RL-only: multicast event subscribe (+=) |
| 0x53 | *(unused)* | | | 0 | not emitted by any shipped function |
| 0x54 | StructInit | args..0x16, expr | RL-only | 655 | RL-only. Struct literal: init statements until 0x16, then the temp variable |
| 0x55 | StrLen | expr | RL-only | 237 | RL-only intrinsic: string length |
| 0x56 | NoneCoalesce | objref, expr, u16 skip, expr | RL-only | 106 | RL-only. a ?? b: temp local, a, skip, b |
| 0x57 | DynArray | u8 subop + ... |  | 16504 | RL-only. All dynamic-array intrinsics moved under one token with a sub-op byte (see ARRAY_OPS) |
| 0x58 | TempResult | expr, expr | RL-only | 70 | RL-only. Stores a call result in a temp local so an array op can be applied to it |
| 0x59 | QWordConst | i64 | RL-only | 118 | RL-only: 64-bit unsigned literal |
| 0x5A | ObjectInit | expr, expr, u16 skip, args..0x16 | RL-only | 76 | RL-only. new-with-initializer block: temp, new-expr, skip, statements..0x16 |
| 0x5B | LocalDecl | expr, expr | RL-only | 1295 | RL-only. Inline local declaration: initializer (or Nothing), variable |
| 0x5C | StructSerialize | expr | RL-only | 20 | RL-only: struct -> JSON/string serialization |
| 0x5D | StateStub | name | RL-only | 221 | RL-only: class-level stub for a function that only exists in states |
| 0x5E | RValue | expr | RL-only | 44446 | RL-only. Wraps a member-access chain that dereferences an object (Context) when its value is read |
| 0x5F | *(unused)* | | | 0 | not emitted by any shipped function |
| 0x60 | SQWordConst | i64 | RL-only | 7 | RL-only: 64-bit signed literal |
| 0x61 | *(unused)* | | | 0 | not emitted by any shipped function |
| 0x62 | *(unused)* | | | 0 | not emitted by any shipped function |
| 0x63 | *(unused)* | | | 0 | not emitted by any shipped function |
| 0x64 | *(unused)* | | | 0 | not emitted by any shipped function |
| 0x65 | *(unused)* | | | 0 | not emitted by any shipped function |
| 0x66 | *(unused)* | | | 0 | not emitted by any shipped function |
| 0x67 | *(unused)* | | | 0 | not emitted by any shipped function |
| 0x68 | *(unused)* | | | 0 | not emitted by any shipped function |
| 0x69 | *(unused)* | | | 0 | not emitted by any shipped function |
| 0x6A | *(unused)* | | | 0 | not emitted by any shipped function |
| 0x6B | *(unused)* | | | 0 | not emitted by any shipped function |
| 0x6C | *(unused)* | | | 0 | not emitted by any shipped function |
| 0x6D | *(unused)* | | | 0 | not emitted by any shipped function |
| 0x6E | *(unused)* | | | 0 | not emitted by any shipped function |
| 0x6F | *(unused)* | | | 0 | not emitted by any shipped function |

## 0x57 dynamic-array sub-ops

| Sub | Name | Operands | Uses |
|---|---|---|---|
| 0x00 | Element | u8, expr, expr | 6662 |
| 0x01 | Length | expr | 3332 |
| 0x02 | Insert | expr, args..0x16 | 13 |
| 0x03 | Remove | expr, args..0x16 | 395 |
| 0x04 | Find | expr, u8, u16 skip, args..0x16 | 606 |
| 0x05 | FindStruct | expr, u8, u16 skip, args..0x16 | 671 |
| 0x06 | Op06 | expr, args..0x16 | 86 |
| 0x07 | AddItem | expr, u16 skip, args..0x16 | 1131 |
| 0x08 | RemoveItem | expr, u16 skip, args..0x16 | 213 |
| 0x09 | InsertItem | expr, u16 skip, args..0x16 | 28 |
| 0x0A | Iterator | expr, expr, expr, u16 target | 1316 |
| 0x0B | Op0B | expr, u16 skip, args..0x16 | 13 |
| 0x0C | Op0C | expr, u16 skip, args..0x16 | 42 |
| 0x0D | Op0D | expr, u16 skip, args..0x16 | 116 |
| 0x0E | Sort | expr, u16 skip, args..0x16 | 35 |
| 0x0F | Op0F | expr, u16 skip, args..0x16 | 3 |
| 0x20 | Op20 | expr, u16 skip, expr, objref, 0x16, expr | 44 |
| 0x21 | Op21 | expr, u16 skip, expr, objref, 0x16, expr | 320 |
| 0x22 | Op22 | expr, u16 skip, expr, objref, 0x16, expr | 274 |
| 0x23 | Op23 | expr, u16 skip, expr, objref, expr, 0x16, expr | 10 |
| 0x24 | Op24 | expr, u16 skip, args..0x16 | 200 |
| 0x25 | Op25 | expr, u16 skip, args..0x16 | 20 |
| 0x26 | Op26 | expr, u16 skip, args..0x16 | 118 |
| 0x27 | Op27 | expr, u16 skip, expr, u16 skip, objref, 0x16, expr | 15 |
| 0x28 | Literal | expr, u16, args..0x16, expr | 223 |
| 0x29 | Op29 | expr, u16 skip, args..0x16 | 344 |
| 0x2A | Op2A | expr, u16 skip, objref, 0x16, expr | 32 |
| 0x2B | Op2B | expr, u16 skip, args..0x16 | 97 |
| 0x2C | Op2C | expr, u16 skip, expr, u16, 0x16 | 14 |
| 0x2E | Op2E | expr, u16 skip, expr, objref, 0x16, expr | 33 |
| 0x2F | Op2F | expr, u16 skip, expr, objref, 0x16, expr | 14 |
| 0x30 | Op30 | expr, u16 skip, args..0x16 | 21 |
| 0x31 | Op31 | expr, u16 skip, expr, u16 skip, objref, 0x16, expr | 20 |
| 0x32 | Op32 | expr, u16 skip, expr, u16 skip, objref, 0x16, expr | 10 |
| 0x33 | Op33 | expr, u16 skip, expr, u16 skip, objref, 0x16, expr | 30 |
| 0x34 | Op34 | expr | 2 |
| 0x35 | Op35 | u8, expr, expr | 1 |

## 0x38 primitive casts

| Code | From | To | Uses |
|---|---|---|---|
| 0x36 | interface | object | 24 |
| 0x39 | rotator | vector | 169 |
| 0x3A | byte | int | 3875 |
| 0x3B | byte | bool | 0 |
| 0x3C | byte | float | 19 |
| 0x3D | int | byte | 444 |
| 0x3E | int | bool | 0 |
| 0x3F | int | float | 1023 |
| 0x40 | bool | byte | 5 |
| 0x41 | bool | int | 3 |
| 0x42 | bool | float | 0 |
| 0x43 | float | byte | 16 |
| 0x44 | float | int | 279 |
| 0x45 | float | bool | 0 |
| 0x47 | object | bool | 0 |
| 0x48 | name | bool | 0 |
| 0x49 | string | byte | 0 |
| 0x4A | string | int | 93 |
| 0x4B | string | bool | 26 |
| 0x4C | string | float | 7 |
| 0x4D | string | vector | 1 |
| 0x4E | string | rotator | 1 |
| 0x4F | vector | bool | 0 |
| 0x50 | vector | rotator | 118 |
| 0x51 | rotator | bool | 0 |
| 0x52 | byte | string | 238 |
| 0x53 | int | string | 841 |
| 0x54 | bool | string | 304 |
| 0x55 | float | string | 192 |
| 0x56 | object | string | 721 |
| 0x57 | name | string | 1292 |
| 0x58 | vector | string | 30 |
| 0x59 | rotator | string | 9 |
| 0x5A | delegate | string | 12 |
| 0x60 | string | name | 134 |
| 0x61 | qword | int | 15 |
| 0x62 | int | qword | 34 |
| 0x63 | qword | string | 56 |
| 0x64 | string | qword | 3 |
| 0x65 | struct | string | 102 |
| 0x67 | uniquenetid | string | 656 |
| 0x68 | qword | float | 1 |
| 0x69 | float | qword | 1 |
| 0x71 | sqword | int | 32 |
| 0x72 | int | sqword | 9 |
| 0x73 | sqword | string | 1 |
| 0x75 | sqword | float | 3 |
| 0x78 | sqword | qword | 3 |

## Native functions

| Index | Bytes | Function | Op | Prec | Signature | Uses |
|---|---|---|---|---|---|---|
| 128 (0x80) | `80` | Object.Left |  |  | string (string S, int I) | 70 |
| 129 (0x81) | `81` | Object.Not_PreBool | ! |  | bool (bool A) | 1790 |
| 130 (0x82) | `82` | Object.AndAnd_BoolBool | && | 30 | bool (bool A, bool B) | 3698 |
| 131 (0x83) | `83` | Object.XorXor_BoolBool | ^^ | 30 | bool (bool A, bool B) | 4 |
| 132 (0x84) | `84` | Object.OrOr_BoolBool | || | 32 | bool (bool A, bool B) | 1506 |
| 133 (0x85) | `85` | Object.MultiplyEqual_ByteByte | *= | 34 | byte (out byte A, byte B) | 0 |
| 134 (0x86) | `86` | Object.DivideEqual_ByteByte | /= | 34 | byte (out byte A, byte B) | 0 |
| 135 (0x87) | `87` | Object.AddEqual_ByteByte | += | 34 | byte (out byte A, byte B) | 9 |
| 136 (0x88) | `88` | Object.SubtractEqual_ByteByte | -= | 34 | byte (out byte A, byte B) | 3 |
| 137 (0x89) | `89` | Object.AddAdd_PreByte | ++ |  | byte (out byte A) | 2 |
| 138 (0x8A) | `8A` | Object.SubtractSubtract_PreByte | -- |  | byte (out byte A) | 0 |
| 139 (0x8B) | `8B` | Object.AddAdd_Byte | ++ |  | byte (out byte A) | 7 |
| 140 (0x8C) | `8C` | Object.SubtractSubtract_Byte | -- |  | byte (out byte A) | 0 |
| 141 (0x8D) | `8D` | Object.Complement_PreInt | ~ |  | int (int A) | 1 |
| 142 (0x8E) | `8E` | Object.EqualEqual_RotatorRotator | == | 24 | bool (Rotator A, Rotator B) | 3 |
| 143 (0x8F) | `8F` | Object.Subtract_PreInt | - |  | int (int A) | 11 |
| 144 (0x90) | `90` | Object.Multiply_IntInt | * | 16 | int (int A, int B) | 63 |
| 145 (0x91) | `91` | Object.Divide_IntInt | / | 16 | int (int A, int B) | 73 |
| 146 (0x92) | `92` | Object.Add_IntInt | + | 20 | int (int A, int B) | 460 |
| 147 (0x93) | `93` | Object.Subtract_IntInt | - | 20 | int (int A, int B) | 542 |
| 148 (0x94) | `94` | Object.LessLess_IntInt | << | 22 | int (int A, int B) | 23 |
| 149 (0x95) | `95` | Object.GreaterGreater_IntInt | >> | 22 | int (int A, int B) | 6 |
| 150 (0x96) | `96` | Object.Less_IntInt | < | 24 | bool (int A, int B) | 1232 |
| 151 (0x97) | `97` | Object.Greater_IntInt | > | 24 | bool (int A, int B) | 1235 |
| 152 (0x98) | `98` | Object.LessEqual_IntInt | <= | 24 | bool (int A, int B) | 162 |
| 153 (0x99) | `99` | Object.GreaterEqual_IntInt | >= | 24 | bool (int A, int B) | 432 |
| 154 (0x9A) | `9A` | Object.EqualEqual_IntInt | == | 24 | bool (int A, int B) | 2805 |
| 155 (0x9B) | `9B` | Object.NotEqual_IntInt | != | 26 | bool (int A, int B) | 1610 |
| 156 (0x9C) | `9C` | Object.And_IntInt | & | 28 | int (int A, int B) | 17 |
| 157 (0x9D) | `9D` | Object.Xor_IntInt | ^ | 28 | int (int A, int B) | 0 |
| 158 (0x9E) | `9E` | Object.Or_IntInt | | | 28 | int (int A, int B) | 9 |
| 159 (0x9F) | `9F` | Object.MultiplyEqual_IntFloat | *= | 34 | int (out int A, float B) | 10 |
| 160 (0xA0) | `A0` | Object.DivideEqual_IntFloat | /= | 34 | int (out int A, float B) | 5 |
| 161 (0xA1) | `A1` | Object.AddEqual_IntInt | += | 34 | int (out int A, int B) | 131 |
| 162 (0xA2) | `A2` | Object.SubtractEqual_IntInt | -= | 34 | int (out int A, int B) | 22 |
| 163 (0xA3) | `A3` | Object.AddAdd_PreInt | ++ |  | int (out int A) | 500 |
| 164 (0xA4) | `A4` | Object.SubtractSubtract_PreInt | -- |  | int (out int A) | 112 |
| 165 (0xA5) | `A5` | Object.AddAdd_Int | ++ |  | int (out int A) | 685 |
| 166 (0xA6) | `A6` | Object.SubtractSubtract_Int | -- |  | int (out int A) | 70 |
| 167 (0xA7) | `A7` | Object.Rand |  |  | int (int Max) | 68 |
| 168 (0xA8) | `A8` | Object.At_StrStr | @ | 40 | string (string A, string B) | 2521 |
| 169 (0xA9) | `A9` | Object.Subtract_PreFloat | - |  | float (float A) | 120 |
| 170 (0xAA) | `AA` | Object.MultiplyMultiply_FloatFloat | ** | 12 | float (float Base, float Exp) | 17 |
| 171 (0xAB) | `AB` | Object.Multiply_FloatFloat | * | 16 | float (float A, float B) | 794 |
| 172 (0xAC) | `AC` | Object.Divide_FloatFloat | / | 16 | float (float A, float B) | 310 |
| 173 (0xAD) | `AD` | Object.Percent_FloatFloat | % | 18 | float (float A, float B) | 2 |
| 174 (0xAE) | `AE` | Object.Add_FloatFloat | + | 20 | float (float A, float B) | 316 |
| 175 (0xAF) | `AF` | Object.Subtract_FloatFloat | - | 20 | float (float A, float B) | 458 |
| 176 (0xB0) | `B0` | Object.Less_FloatFloat | < | 24 | bool (float A, float B) | 340 |
| 177 (0xB1) | `B1` | Object.Greater_FloatFloat | > | 24 | bool (float A, float B) | 556 |
| 178 (0xB2) | `B2` | Object.LessEqual_FloatFloat | <= | 24 | bool (float A, float B) | 152 |
| 179 (0xB3) | `B3` | Object.GreaterEqual_FloatFloat | >= | 24 | bool (float A, float B) | 144 |
| 180 (0xB4) | `B4` | Object.EqualEqual_FloatFloat | == | 24 | bool (float A, float B) | 90 |
| 181 (0xB5) | `B5` | Object.NotEqual_FloatFloat | != | 26 | bool (float A, float B) | 91 |
| 182 (0xB6) | `B6` | Object.MultiplyEqual_FloatFloat | *= | 34 | float (out float A, float B) | 89 |
| 183 (0xB7) | `B7` | Object.DivideEqual_FloatFloat | /= | 34 | float (out float A, float B) | 15 |
| 184 (0xB8) | `B8` | Object.AddEqual_FloatFloat | += | 34 | float (out float A, float B) | 203 |
| 185 (0xB9) | `B9` | Object.SubtractEqual_FloatFloat | -= | 34 | float (out float A, float B) | 55 |
| 186 (0xBA) | `BA` | Object.Abs |  |  | float (float A) | 157 |
| 187 (0xBB) | `BB` | Object.Sin |  |  | float (float A) | 5 |
| 188 (0xBC) | `BC` | Object.Cos |  |  | float (float A) | 4 |
| 189 (0xBD) | `BD` | Object.Tan |  |  | float (float A) | 4 |
| 190 (0xBE) | `BE` | Object.Atan |  |  | float (float A) | 1 |
| 191 (0xBF) | `BF` | Object.ComplementEqual_StrStr | ~= | 24 | bool (string A, string B) | 131 |
| 192 (0xC0) | `C0` | Object.NotEqual_StrStr | != | 26 | bool (string A, string B) | 299 |
| 193 (0xC1) | `C1` | Object.Sqrt |  |  | float (float A) | 11 |
| 194 (0xC2) | `C2` | Object.Square |  |  | float (float A) | 46 |
| 195 (0xC3) | `C3` | Object.FRand |  |  | float () | 40 |
| 196 (0xC4) | `C4` | Object.GreaterGreaterGreater_IntInt | >>> | 22 | int (int A, int B) | 0 |
| 197 (0xC5) | `C5` | Object.IsA |  |  | bool (name ClassName) | 16 |
| 198 (0xC6) | `C6` | Object.MultiplyEqual_ByteFloat | *= | 34 | byte (out byte A, float B) | 6 |
| 199 (0xC7) | `C7` | Object.Round |  |  | int (float A) | 26 |
| 201 (0xC9) | `C9` | Object.Repl |  |  | string (string Src, string Match, string With, optional bool bCaseSensitive) | 242 |
| 202 (0xCA) | `CA` | Object.Trim |  |  | string (string Src) | 16 |
| 203 (0xCB) | `CB` | Object.NotEqual_RotatorRotator | != | 26 | bool (Rotator A, Rotator B) | 7 |
| 204 (0xCC) | `CC` | Object.EqualEqual_StrStr | == | 24 | bool (string A, string B) | 540 |
| 205 (0xCD) | `CD` | Object.GotoState |  |  | void (optional name NewState, optional name Label, optional bool bForceEvents, optional bool bKeepStack) | 136 |
| 206 (0xCE) | `CE` | Object.NotEqual_ObjectObject | != | 26 | bool (Object A, Object B) | 5454 |
| 207 (0xCF) | `CF` | Object.EqualEqual_ObjectObject | == | 24 | bool (Object A, Object B) | 2157 |
| 208 (0xD0) | `D0` | Object.Mid |  |  | string (string S, int I, optional int J) | 81 |
| 209 (0xD1) | `D1` | Object.InStr |  |  | int (string S, string T, optional bool bSearchFromRight, optional bool bIgnoreCase, optional int StartPos) | 103 |
| 210 (0xD2) | `D2` | Object.ComplementEqual_FloatFloat | ~= | 24 | bool (float A, float B) | 0 |
| 211 (0xD3) | `D3` | Object.Subtract_PreVector | - |  | Vector (Vector A) | 47 |
| 212 (0xD4) | `D4` | Object.Multiply_VectorFloat | * | 16 | Vector (Vector A, float B) | 333 |
| 213 (0xD5) | `D5` | Object.Multiply_FloatVector | * | 16 | Vector (float A, Vector B) | 40 |
| 214 (0xD6) | `D6` | Object.Divide_VectorFloat | / | 16 | Vector (Vector A, float B) | 26 |
| 215 (0xD7) | `D7` | Object.Add_VectorVector | + | 20 | Vector (Vector A, Vector B) | 298 |
| 216 (0xD8) | `D8` | Object.Subtract_VectorVector | - | 20 | Vector (Vector A, Vector B) | 476 |
| 217 (0xD9) | `D9` | Object.EqualEqual_VectorVector | == | 24 | bool (Vector A, Vector B) | 13 |
| 218 (0xDA) | `DA` | Object.NotEqual_VectorVector | != | 26 | bool (Vector A, Vector B) | 16 |
| 219 (0xDB) | `DB` | Object.Dot_VectorVector | Dot | 16 | float (Vector A, Vector B) | 156 |
| 220 (0xDC) | `DC` | Object.Cross_VectorVector | Cross | 16 | Vector (Vector A, Vector B) | 13 |
| 221 (0xDD) | `DD` | Object.MultiplyEqual_VectorFloat | *= | 34 | Vector (out Vector A, float B) | 2 |
| 222 (0xDE) | `DE` | Object.DivideEqual_VectorFloat | /= | 34 | Vector (out Vector A, float B) | 6 |
| 223 (0xDF) | `DF` | Object.AddEqual_VectorVector | += | 34 | Vector (out Vector A, Vector B) | 54 |
| 224 (0xE0) | `E0` | Object.SubtractEqual_VectorVector | -= | 34 | Vector (out Vector A, Vector B) | 11 |
| 225 (0xE1) | `E1` | Object.VSize |  |  | float (Vector A) | 167 |
| 226 (0xE2) | `E2` | Object.Normal |  |  | Vector (Vector A) | 156 |
| 227 (0xE3) | `E3` | Object.Normal2D |  |  | Vector (Vector A) | 44 |
| 228 (0xE4) | `E4` | Object.VSizeSq |  |  | float (Vector A) | 67 |
| 229 (0xE5) | `E5` | Object.GetAxes |  |  | void (Rotator A, out Vector X, out Vector Y, out Vector Z) | 18 |
| 230 (0xE6) | `E6` | Object.GetUnAxes |  |  | void (Rotator A, out Vector X, out Vector Y, out Vector Z) | 0 |
| 231 (0xE7) | `E7` | Object.LogInternal |  |  | void (string S, optional name Tag, optional bool bFileOnly) | 1752 |
| 232 (0xE8) | `E8` | Object.WarnInternal |  |  | void (string S) | 393 |
| 233 (0xE9) | `E9` | Object.VSize2D |  |  | float (Vector A) | 42 |
| 234 (0xEA) | `EA` | Object.Right |  |  | string (string S, int I) | 20 |
| 235 (0xEB) | `EB` | Object.Caps |  |  | string (string S) | 21 |
| 236 (0xEC) | `EC` | Object.Chr |  |  | string (int I) | 22 |
| 237 (0xED) | `ED` | Object.Asc |  |  | int (string S) | 1 |
| 238 (0xEE) | `EE` | Object.Locs |  |  | string (string S) | 7 |
| 239 (0xEF) | `EF` | Object.Len |  |  | int (string S) | 222 |
| 240 (0xF0) | `F0` | Object.Greater_StrStr | > | 24 | bool (string A, string B) | 4 |
| 241 (0xF1) | `F1` | Object.Less_StrStr | < | 24 | bool (string A, string B) | 7 |
| 242 (0xF2) | `F2` | Object.EqualEqual_BoolBool | == | 24 | bool (bool A, bool B) | 1568 |
| 243 (0xF3) | `F3` | Object.NotEqual_BoolBool | != | 26 | bool (bool A, bool B) | 91 |
| 244 (0xF4) | `F4` | Object.FMin |  |  | float (float A, float B) | 100 |
| 245 (0xF5) | `F5` | Object.FMax |  |  | float (float A, float B) | 101 |
| 246 (0xF6) | `F6` | Object.FClamp |  |  | float (float V, float A, float B) | 101 |
| 247 (0xF7) | `F7` | Object.Lerp |  |  | float (float A, float B, float Alpha) | 88 |
| 248 (0xF8) | `F8` | Object.Concat_StrStr | $ | 40 | string (string A, string B) | 5131 |
| 249 (0xF9) | `F9` | Object.Min |  |  | int (int A, int B) | 63 |
| 250 (0xFA) | `FA` | Object.Max |  |  | int (int A, int B) | 98 |
| 251 (0xFB) | `FB` | Object.Clamp |  |  | int (int V, int A, int B) | 48 |
| 252 (0xFC) | `FC` | Object.VRand |  |  | Vector () | 3 |
| 253 (0xFD) | `FD` | Object.Percent_IntInt | % | 18 | int (int A, int B) | 56 |
| 254 (0xFE) | `FE` | Object.EqualEqual_NameName | == | 24 | bool (name A, name B) | 659 |
| 255 (0xFF) | `FF` | Object.NotEqual_NameName | != | 26 | bool (name A, name B) | 145 |
| 256 (0x100) | `71 00` | Actor.Sleep |  |  | void (float Seconds) | 17 |
| 258 (0x102) | `71 02` | Object.ClassIsChildOf |  |  | bool (class<Object> TestClass, class<Object> ParentClass) | 17 |
| 261 (0x105) | `71 05` | Actor.FinishAnim |  |  | void (AnimNodeSequence SeqNode, optional bool bFinishOnBlendOut) | 0 |
| 262 (0x106) | `71 06` | Actor.SetCollision |  |  | void (optional bool bNewColActors, optional bool bNewBlockActors, optional bool bNewIgnoreEncroachers) | 34 |
| 266 (0x10A) | `71 0A` | Actor.Move |  |  | bool (Vector delta) | 0 |
| 267 (0x10B) | `71 0B` | Actor.SetLocation |  |  | bool (Vector NewLocation) | 67 |
| 270 (0x10E) | `71 0E` | Object.Add_QuatQuat | + | 16 | Quat (Quat A, Quat B) | 0 |
| 271 (0x10F) | `71 0F` | Object.Subtract_QuatQuat | - | 16 | Quat (Quat A, Quat B) | 0 |
| 272 (0x110) | `71 10` | Actor.SetOwner |  |  | void (Actor NewOwner) | 18 |
| 275 (0x113) | `71 13` | Object.LessLess_VectorRotator | << | 22 | Vector (Vector A, Rotator B) | 39 |
| 276 (0x114) | `71 14` | Object.GreaterGreater_VectorRotator | >> | 22 | Vector (Vector A, Rotator B) | 130 |
| 277 (0x115) | `71 15` | Actor.Trace |  |  | Actor (out Vector HitLocation, out Vector HitNormal, Vector TraceEnd, optional Vector TraceStart, optional bool bTraceActors, optional Vector Extent, optional out TraceHitInfo HitInfo, optional int ExtraTraceFlags) | 28 |
| 279 (0x117) | `71 17` | Actor.Destroy |  |  | bool () | 147 |
| 280 (0x118) | `71 18` | Actor.SetTimer |  |  | void (float InRate, optional bool inbLoop, optional name inTimerFunc, optional Object inObj) | 127 |
| 281 (0x119) | `71 19` | Object.IsInState |  |  | bool (name TestState, optional bool bTestStateStack) | 17 |
| 282 (0x11A) | `71 1A` | Actor.SetStateTimer |  |  | void (float InRate, optional bool inbLoop, optional name inTimerFunc) | 31 |
| 283 (0x11B) | `71 1B` | Actor.SetCollisionSize |  |  | void (float NewRadius, float NewHeight) | 0 |
| 284 (0x11C) | `71 1C` | Object.GetStateName |  |  | name () | 366 |
| 287 (0x11F) | `71 1F` | Object.Multiply_RotatorFloat | * | 16 | Rotator (Rotator A, float B) | 14 |
| 288 (0x120) | `71 20` | Object.Multiply_FloatRotator | * | 16 | Rotator (float A, Rotator B) | 0 |
| 289 (0x121) | `71 21` | Object.Divide_RotatorFloat | / | 16 | Rotator (Rotator A, float B) | 1 |
| 290 (0x122) | `71 22` | Object.MultiplyEqual_RotatorFloat | *= | 34 | Rotator (out Rotator A, float B) | 1 |
| 291 (0x123) | `71 23` | Object.DivideEqual_RotatorFloat | /= | 34 | Rotator (out Rotator A, float B) | 0 |
| 296 (0x128) | `71 28` | Object.Multiply_VectorVector | * | 16 | Vector (Vector A, Vector B) | 7 |
| 297 (0x129) | `71 29` | Object.MultiplyEqual_VectorVector | *= | 34 | Vector (out Vector A, Vector B) | 0 |
| 298 (0x12A) | `71 2A` | Actor.SetBase |  |  | void (Actor NewBase, optional Vector NewFloor, optional SkeletalMeshComponent SkelComp, optional name AttachName) | 13 |
| 299 (0x12B) | `71 2B` | Actor.SetRotation |  |  | bool (Rotator NewRotation) | 74 |
| 300 (0x12C) | `71 2C` | Object.MirrorVectorByNormal |  |  | Vector (Vector InVect, Vector InNormal) | 1 |
| 304 (0x130) | `71 30` | Actor.AllActors |  |  | void (class<Actor> BaseClass, out Actor Actor, optional class<Interface> InterfaceClass) | 26 |
| 305 (0x131) | `71 31` | Actor.ChildActors |  |  | void (class<Actor> BaseClass, out Actor Actor) | 3 |
| 306 (0x132) | `71 32` | Actor.BasedActors |  |  | void (class<Actor> BaseClass, out Actor Actor) | 2 |
| 307 (0x133) | `71 33` | Actor.TouchingActors |  |  | void (class<Actor> BaseClass, out Actor Actor) | 7 |
| 309 (0x135) | `71 35` | Actor.TraceActors |  |  | void (class<Actor> BaseClass, out Actor Actor, out Vector HitLoc, out Vector HitNorm, Vector End, optional Vector Start, optional Vector Extent, optional out TraceHitInfo HitInfo, optional int ExtraTraceFlags) | 2 |
| 311 (0x137) | `71 37` | Actor.VisibleActors |  |  | void (class<Actor> BaseClass, out Actor Actor, optional float Radius, optional Vector Loc) | 0 |
| 312 (0x138) | `71 38` | Actor.VisibleCollidingActors |  |  | void (class<Actor> BaseClass, out Actor Actor, float Radius, optional Vector Loc, optional bool bIgnoreHidden, optional Vector Extent, optional bool bTraceActors, optional class<Interface> InterfaceClass, optional out TraceHitInfo HitInfo) | 2 |
| 313 (0x139) | `71 39` | Actor.DynamicActors |  |  | void (class<Actor> BaseClass, out Actor Actor, optional class<Interface> InterfaceClass) | 30 |
| 316 (0x13C) | `71 3C` | Object.Add_RotatorRotator | + | 20 | Rotator (Rotator A, Rotator B) | 32 |
| 317 (0x13D) | `71 3D` | Object.Subtract_RotatorRotator | - | 20 | Rotator (Rotator A, Rotator B) | 15 |
| 318 (0x13E) | `71 3E` | Object.AddEqual_RotatorRotator | += | 34 | Rotator (out Rotator A, Rotator B) | 19 |
| 319 (0x13F) | `71 3F` | Object.SubtractEqual_RotatorRotator | -= | 34 | Rotator (out Rotator A, Rotator B) | 1 |
| 320 (0x140) | `71 40` | Object.RotRand |  |  | Rotator (optional bool bRoll) | 2 |
| 321 (0x141) | `71 41` | Actor.CollidingActors |  |  | void (class<Actor> BaseClass, out Actor Actor, float Radius, optional Vector Loc, optional bool bUseOverlapCheck, optional class<Interface> InterfaceClass, optional out TraceHitInfo HitInfo) | 3 |
| 322 (0x142) | `71 42` | Object.ConcatEqual_StrStr | $= | 44 | string (out string A, string B) | 149 |
| 323 (0x143) | `71 43` | Object.AtEqual_StrStr | @= | 44 | string (out string A, string B) | 8 |
| 324 (0x144) | `71 44` | Object.SubtractEqual_StrStr | -= | 45 | string (out string A, string B) | 2 |
| 325 (0x145) | `71 45` | Object.RLerp |  |  | Rotator (Rotator A, Rotator B, float Alpha, optional bool bShortestPath) | 22 |
| 326 (0x146) | `71 46` | Object.LessEqual_StrStr | <= | 24 | bool (string A, string B) | 5 |
| 327 (0x147) | `71 47` | Object.GreaterEqual_StrStr | >= | 24 | bool (string A, string B) | 5 |
| 328 (0x148) | `71 48` | Object.Exp |  |  | float (float A) | 0 |
| 329 (0x149) | `71 49` | Object.Loge |  |  | float (float A) | 0 |
| 330 (0x14A) | `71 4A` | Object.Normalize |  |  | Rotator (Rotator Rot) | 21 |
| 332 (0x14C) | `71 4C` | Object.Enable |  |  | void (name ProbeFunc) | 2 |
| 333 (0x14D) | `71 4D` | Object.Disable |  |  | void (name ProbeFunc) | 1 |
| 500 (0x1F4) | `71 F4` | Controller.MoveTo |  |  | void (Vector NewDestination, optional Actor ViewFocus, optional float DestinationOffset, optional bool bShouldWalk) | 0 |
| 502 (0x1F6) | `71 F6` | Controller.MoveToward |  |  | void (Actor NewTarget, optional Actor ViewFocus, optional float DestinationOffset, optional bool bUseStrafing, optional bool bShouldWalk) | 2 |
| 508 (0x1FC) | `71 FC` | Controller.FinishRotation |  |  | void () | 0 |
| 512 (0x200) | `72 00` | Actor.MakeNoise |  |  | void (float Loudness, optional name NoiseType) | 1 |
| 514 (0x202) | `72 02` | Controller.LineOfSightTo |  |  | bool (Actor Other, optional Vector chkLocation, optional bool bTryAlternateTargetLoc) | 3 |
| 517 (0x205) | `72 05` | Controller.FindPathToward |  |  | Actor (Actor anActor, optional bool bWeightDetours, optional int MaxPathLength, optional bool bReturnPartial) | 1 |
| 518 (0x206) | `72 06` | Controller.FindPathTo |  |  | Actor (Vector aPoint, optional int MaxPathLength, optional bool bReturnPartial) | 1 |
| 520 (0x208) | `72 08` | Controller.ActorReachable |  |  | bool (Actor anActor) | 2 |
| 521 (0x209) | `72 09` | Controller.PointReachable |  |  | bool (Vector aPoint) | 1 |
| 524 (0x20C) | `72 0C` | PlayerController.FindStairRotation |  |  | int (float DeltaTime) | 0 |
| 525 (0x20D) | `72 0D` | Controller.FindRandomDest |  |  | NavigationPoint () | 0 |
| 526 (0x20E) | `72 0E` | Controller.PickWallAdjust |  |  | bool (Vector HitNormal) | 0 |
| 527 (0x20F) | `72 0F` | Controller.WaitForLanding |  |  | void (optional float waitDuration) | 0 |
| 532 (0x214) | `72 14` | Actor.PlayerCanSeeMe |  |  | bool (optional bool bForceLOSCheck) | 0 |
| 533 (0x215) | `72 15` | Controller.CanSee |  |  | bool (Pawn Other) | 0 |
| 536 (0x218) | `72 18` | Object.SaveConfig |  |  | void () | 5 |
| 537 (0x219) | `72 19` | Controller.CanSeeByPoints |  |  | bool (Vector ViewLocation, Vector TestLocation, Rotator ViewRotation) | 0 |
| 546 (0x222) | `72 22` | PlayerController.UpdateURL |  |  | void (string NewOption, string NewValue, bool bSave1Default) | 0 |
| 547 (0x223) | `72 23` | Actor.GetURLMap |  |  | string () | 1 |
| 548 (0x224) | `72 24` | Actor.FastTrace |  |  | bool (Vector TraceEnd, optional Vector TraceStart, optional Vector BoxExtent, optional bool bTraceBullet) | 15 |
| 1500 (0x5DC) | `75 DC` | Object.ProjectOnTo |  |  | Vector (Vector X, Vector Y) | 1 |
| 1501 (0x5DD) | `75 DD` | Object.IsZero |  |  | bool (Vector A) | 23 |
| 3969 (0xF81) | `7F 81` | Actor.MoveSmooth |  |  | bool (Vector delta) | 5 |
| 3970 (0xF82) | `7F 82` | Actor.SetPhysics |  |  | void (EPhysics newPhysics) | 44 |
| 3971 (0xF83) | `7F 83` | Actor.AutonomousPhysics |  |  | void (float DeltaSeconds) | 2 |
