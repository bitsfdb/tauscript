//! Token tables for Rocket League bytecode (UE3 build 868 / licensee 34).
//!
//! Operand layout letters:
//!   E expression   R object ref (4 bytes disk, 8 memory)   N FName   B byte
//!   W u16   S u16 skip (memory size of the following span)   J u16 jump target
//!   I i32   F f32   Q i64   Z ansi string   U utf-16 string
//!   P expressions until 0x16   T literal 0x16   V literal 0x15
//!   C case operand   L label table   D dynamic array sub-op

pub const EXT_NATIVE_FIRST: u8 = 0x70;
pub const FIRST_NATIVE: u8 = 0x80;
pub const END_OF_SCRIPT: u8 = 0x4C;
pub const END_PARMS: u8 = 0x16;
pub const END_PARM_VALUE: u8 = 0x15;

/// (token, name, layout)
pub static TOKENS: &[(u8, &str, &str)] = &[
    (0x01, "InstanceVariable", "R"),
    (0x02, "DefaultVariable", "R"),
    (0x03, "StateVariable", "R"),
    (0x04, "Return", "E"),
    (0x05, "Switch", "RBE"),
    (0x06, "Jump", "J"),
    (0x07, "JumpIfNot", "JE"),
    (0x08, "Stop", ""),
    (0x09, "Assert", "WBE"),
    (0x0A, "Case", "C"),
    (0x0B, "Nothing", ""),
    (0x0C, "LabelTable", "L"),
    (0x0D, "GotoLabel", "E"),
    (0x0E, "EatReturnValue", "RE"),
    (0x0F, "Let", "EE"),
    (0x10, "DynArrayElement", "EE"),
    (0x11, "New", "EEEEE"),
    (0x12, "ClassContext", "BESRBE"),
    (0x13, "MetaCast", "RE"),
    (0x14, "LetBool", "EE"),
    (0x15, "EndParmValue", ""),
    (0x16, "EndFunctionParms", ""),
    (0x17, "Self", ""),
    (0x18, "Skip", "SE"),
    (0x19, "Context", "BESRBE"),
    (0x1A, "ArrayElement", "EE"),
    (0x1B, "VirtualFunction", "NP"),
    (0x1C, "FinalFunction", "RP"),
    (0x1D, "IntConst", "I"),
    (0x1E, "FloatConst", "F"),
    (0x1F, "StringConst", "Z"),
    (0x20, "ObjectConst", "R"),
    (0x21, "NameConst", "N"),
    (0x22, "RotationConst", "III"),
    (0x23, "VectorConst", "FFF"),
    (0x24, "ByteConst", "B"),
    (0x25, "IntZero", ""),
    (0x26, "IntOne", ""),
    (0x27, "True", ""),
    (0x28, "False", ""),
    (0x29, "NativeParm", "R"),
    (0x2A, "NoObject", ""),
    (0x2B, "LocalVariable", "R"),
    (0x2C, "IntConstByte", "B"),
    (0x2D, "BoolVariable", "E"),
    (0x2E, "DynamicCast", "RE"),
    (0x2F, "Iterator", "EJ"),
    (0x30, "IteratorPop", ""),
    (0x31, "IteratorNext", ""),
    (0x32, "StructCmpEq", "REE"),
    (0x33, "StructCmpNe", "REE"),
    (0x34, "UnicodeStringConst", "U"),
    (0x35, "StructMember", "RRBBE"),
    (0x37, "GlobalFunction", "NP"),
    (0x38, "PrimitiveCast", "BE"),
    (0x3A, "ReturnNothing", "R"),
    (0x3B, "EqualEqual_DelDel", "EET"),
    (0x3C, "NotEqual_DelDel", "EET"),
    (0x3D, "EqualEqual_DelFunc", "EET"),
    (0x3E, "NotEqual_DelFunc", "EET"),
    (0x3F, "EmptyDelegate", ""),
    (0x42, "DelegateFunction", "BRNP"),
    (0x43, "DelegateProperty", "NR"),
    (0x44, "LetDelegate", "EE"),
    (0x45, "Conditional", "ESESE"),
    (0x46, "LocalOutVariable", "R"),
    (0x47, "DefaultParmValue", "SEV"),
    (0x48, "EmptyParmValue", ""),
    (0x49, "InstanceDelegate", "N"),
    (0x4A, "InterfaceContext", "E"),
    (0x4B, "InterfaceCast", "RE"),
    (0x4C, "EndOfScript", ""),
    (0x4D, "ForEachRef", "JE"),
    (0x50, "EventAddOnce", "EE"),
    (0x51, "EventRemove", "EE"),
    (0x52, "EventAdd", "EE"),
    (0x54, "StructInit", "PE"),
    (0x55, "StrLen", "E"),
    (0x56, "NoneCoalesce", "RESE"),
    (0x57, "DynArray", "D"),
    (0x58, "TempResult", "EE"),
    (0x59, "QWordConst", "Q"),
    (0x5A, "ObjectInit", "EESP"),
    (0x5B, "LocalDecl", "EE"),
    (0x5C, "StructSerialize", "E"),
    (0x5D, "StateStub", "N"),
    (0x5E, "RValue", "E"),
    (0x60, "SQWordConst", "Q"),
];

/// (sub-op, name, layout)
pub static ARRAY_OPS: &[(u8, &str, &str)] = &[
    (0x00, "Element", "BEE"),
    (0x01, "Length", "E"),
    (0x02, "Insert", "EP"),
    (0x03, "Remove", "EP"),
    (0x04, "Find", "EBSP"),
    (0x05, "FindStruct", "EBSP"),
    (0x06, "Op06", "EP"),
    (0x07, "AddItem", "ESP"),
    (0x08, "RemoveItem", "ESP"),
    (0x09, "InsertItem", "ESP"),
    (0x0A, "Iterator", "EEEJ"),
    (0x0B, "Op0B", "ESP"),
    (0x0C, "Op0C", "ESP"),
    (0x0D, "Op0D", "ESP"),
    (0x0E, "Sort", "ESP"),
    (0x0F, "Op0F", "ESP"),
    (0x20, "Op20", "ESERTE"),
    (0x21, "Op21", "ESERTE"),
    (0x22, "Op22", "ESERTE"),
    (0x23, "Op23", "ESERETE"),
    (0x24, "Op24", "ESP"),
    (0x25, "Op25", "ESP"),
    (0x26, "Op26", "ESP"),
    (0x27, "Op27", "ESESRTE"),
    (0x28, "Literal", "EWPE"),
    (0x29, "Op29", "ESP"),
    (0x2A, "Op2A", "ESRTE"),
    (0x2B, "Op2B", "ESP"),
    (0x2C, "Op2C", "ESEWT"),
    (0x2E, "Op2E", "ESERTE"),
    (0x2F, "Op2F", "ESERTE"),
    (0x30, "Op30", "ESP"),
    (0x31, "Op31", "ESESRTE"),
    (0x32, "Op32", "ESESRTE"),
    (0x33, "Op33", "ESESRTE"),
    (0x34, "Op34", "E"),
    (0x35, "Op35", "BEE"),
];

/// (code, from, to)
pub static CASTS: &[(u8, &str, &str)] = &[
    (0x36, "interface", "object"),
    (0x39, "rotator", "vector"),
    (0x3A, "byte", "int"),
    (0x3B, "byte", "bool"),
    (0x3C, "byte", "float"),
    (0x3D, "int", "byte"),
    (0x3E, "int", "bool"),
    (0x3F, "int", "float"),
    (0x40, "bool", "byte"),
    (0x41, "bool", "int"),
    (0x42, "bool", "float"),
    (0x43, "float", "byte"),
    (0x44, "float", "int"),
    (0x45, "float", "bool"),
    (0x47, "object", "bool"),
    (0x48, "name", "bool"),
    (0x49, "string", "byte"),
    (0x4A, "string", "int"),
    (0x4B, "string", "bool"),
    (0x4C, "string", "float"),
    (0x4D, "string", "vector"),
    (0x4E, "string", "rotator"),
    (0x4F, "vector", "bool"),
    (0x50, "vector", "rotator"),
    (0x51, "rotator", "bool"),
    (0x52, "byte", "string"),
    (0x53, "int", "string"),
    (0x54, "bool", "string"),
    (0x55, "float", "string"),
    (0x56, "object", "string"),
    (0x57, "name", "string"),
    (0x58, "vector", "string"),
    (0x59, "rotator", "string"),
    (0x5A, "delegate", "string"),
    (0x60, "string", "name"),
    (0x61, "qword", "int"),
    (0x62, "int", "qword"),
    (0x63, "qword", "string"),
    (0x64, "string", "qword"),
    (0x65, "struct", "string"),
    (0x67, "uniquenetid", "string"),
    (0x68, "qword", "float"),
    (0x69, "float", "qword"),
    (0x71, "sqword", "int"),
    (0x72, "int", "sqword"),
    (0x73, "sqword", "string"),
    (0x75, "sqword", "float"),
    (0x78, "sqword", "qword"),
];

const fn index(table: &[(u8, &str, &str)]) -> [u8; 256] {
    let mut out = [0xFF; 256];
    let mut i = 0;
    while i < table.len() {
        out[table[i].0 as usize] = i as u8;
        i += 1;
    }
    out
}

static TOKEN_INDEX: [u8; 256] = index(TOKENS);
static ARRAY_INDEX: [u8; 256] = index(ARRAY_OPS);
static CAST_INDEX: [u8; 256] = index(CASTS);

fn get(table: &'static [(u8, &str, &str)], index: &[u8; 256], k: u8) -> Option<(&'static str, &'static str)> {
    table.get(index[k as usize] as usize).map(|t| (t.1, t.2))
}

/// (name, layout) of a token.
pub fn token(t: u8) -> Option<(&'static str, &'static str)> {
    get(TOKENS, &TOKEN_INDEX, t)
}

/// (name, layout) of a dynamic array sub-op.
pub fn array_op(s: u8) -> Option<(&'static str, &'static str)> {
    get(ARRAY_OPS, &ARRAY_INDEX, s)
}

/// (from, to) of a primitive cast.
pub fn cast(c: u8) -> Option<(&'static str, &'static str)> {
    get(CASTS, &CAST_INDEX, c)
}

pub fn token_by_name(n: &str) -> Option<u8> {
    TOKENS.iter().find(|t| t.1.eq_ignore_ascii_case(n)).map(|t| t.0)
}

pub fn array_op_by_name(n: &str) -> Option<u8> {
    ARRAY_OPS.iter().find(|t| t.1.eq_ignore_ascii_case(n)).map(|t| t.0)
}

/// Cast code for a (from, to) pair.
pub fn cast_code(from: &str, to: &str) -> Option<u8> {
    if from == "array" && to == "string" {
        return Some(0x65);
    }
    CASTS.iter().find(|c| c.1 == from && c.2 == to).map(|c| c.0)
}

/// Whether a type name can be the target of a cast.
pub fn is_cast_dst(n: &str) -> bool {
    matches!(n, "qword" | "sqword" | "object") || CASTS.iter().any(|c| c.2 == n)
}

pub fn binary_prec(op: &str) -> Option<u32> {
    Some(match op {
        "**" => 12,
        "*" => 16,
        "/" => 16,
        "%" => 18,
        "+" => 20,
        "-" => 20,
        "<<" => 22,
        ">>" => 22,
        ">>>" => 22,
        "<" => 24,
        ">" => 24,
        "<=" => 24,
        ">=" => 24,
        "==" => 24,
        "~=" => 24,
        "!=" => 26,
        "&" => 28,
        "^" => 28,
        "|" => 28,
        "&&" => 30,
        "^^" => 30,
        "||" => 32,
        "*=" => 34,
        "/=" => 34,
        "+=" => 34,
        "-=" => 45,
        "$" => 40,
        "@" => 40,
        "$=" => 44,
        "@=" => 44,
        _ => return None,
    })
}
