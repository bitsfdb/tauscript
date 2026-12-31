# How the compiler works

The compiler turns `.tas` source into Rocket League bytecode and writes it into a copy of the package. Its goal is to produce the same bytes the game's own compiler would have produced for the same code. The code is in [`lexer.py`](../lexer.py), [`compiler.py`](../compiler.py) and [`patcher.py`](../patcher.py).

## 1. Splitting the source

[`patcher.split_units`](../patcher.py) finds each `function Class.Name { ... }` and `state Class.Name { ... }` block in the file by matching braces. It skips over strings and `//` comments while doing so. Anything outside a block, such as the header comments the decompiler writes, is ignored. Each block's path is looked up in the loaded game, case-insensitively, and its body is compiled separately.

## 2. Tokenizing

[`lexer.py`](../lexer.py) splits the body into identifiers, numbers, strings, names and punctuation. Line comments (`//`) and block comments (`/* */`) are skipped. A number can carry a suffix that chooses its encoding:

| Suffix | Token |
|---|---|
| `b` | `ByteConst` |
| `i` | `IntConst` |
| `q` | `QWordConst` |
| `s` | `SQWordConst` |
| `f` | `FloatConst` |

Without a suffix, an integer gets the smallest encoding (see [bytecode.md](bytecode.md#integer-literals)), and a number with a decimal point or exponent becomes a `FloatConst`.

## 3. Scope

A `Scope` holds everything a function body can refer to:

- The function's parameters and local variables
- The members of its enclosing state, if it has one
- The members of its class, including inherited members found by walking the superclass chain
- Every object in the nine loaded packages, by path, for explicit references such as `@Engine.Actor`

A bare identifier is looked up in the same order: locals, then state members, then class members. A local becomes `LocalVariable`, an `out` parameter becomes `LocalOutVariable`, a parameter of a native function becomes `NativeParm`, and a class member becomes `InstanceVariable`.

## 4. Parsing and types

The parser reads statements and expressions and builds the same node trees the decoder produces. As it goes, it works out the type of every expression (int, float, string, a specific class, a struct, an array of something, and so on). The types are needed for three things:

- **Operator overloads.** An operator such as `+` is a family of native functions (`Add_IntInt`, `Add_FloatFloat`, `Add_VectorVector` and others). The compiler picks the one whose parameter types match the operands. Precedence follows UnrealScript's.
- **Member access.** `obj.Field` produces a `Context` node when `obj` is an object and a `StructMember` node when it is a struct.
- **Calls.** A call by name is resolved against the current scope, or against the type of the object it is called on. Then:
  - A final native function becomes a native call by index.
  - Any other final function becomes `FinalFunction` with a reference to that function.
  - A non-final function becomes `VirtualFunction` with the function's name.
  - A delegate property becomes `DelegateFunction`.

  `_` skips an optional argument. A call with one argument whose name is a type, such as `int(x)` or `Car_TA(x)`, is compiled as a cast.

Any construct can also be written in fallback form, `#TokenName(...)`, which produces exactly the node described with no interpretation.

## 5. Implicit details

Some bytes in Rocket League bytecode depend on how a value is used rather than on what the code says. The compiler fills them in automatically:

- **RValue wrapper.** A read through an object is wrapped in `RValue` (`0x5E`). Writes, and reads of variables that belong to a compiler-generated closure class, are not wrapped. `rv(x)` and `raw(x)` override this rule.
- **Write flags.** When a struct member is written, as an assignment target or an `out` argument, `StructMember`'s write flag is set to 1. When an instance or default variable is written through `Context`, the field reference is set to 0.
- **Context flag.** `obj?.Field` sets the safe-access flag, and `obj.Field` leaves it clear.

## 6. References, names and imports

Every object the code refers to must become an object reference that is valid in the package being compiled:

- An object exported by the same package uses its export index.
- An object in another package uses an existing import entry when one exists with the same path.
- Otherwise the compiler adds a chain of import entries for it. Existing package, class and outer entries are reused, and only the missing ones are added.

A name literal or call name that is missing from the name table is added to it. `verify` turns off adding names and imports, because the original code never needs them.

## 7. Assembling

The assembler writes the node tree to bytes. It tracks the disk offset and the memory offset separately, adding 8 bytes of memory for each 4-byte object reference. As it goes:

- **Skip sizes** are computed from the memory size of the spans they cover (see [bytecode.md](bytecode.md#skip-sizes)).
- **Jump targets** that refer to labels are left blank at first. Once every statement has been placed, each blank is filled with the memory offset of the statement that follows the label.
- **`EndOfScript`** is appended at the end.

The result is the new bytecode and its memory size.

## 8. Writing the package

[`patcher.build_export`](../patcher.py) builds the function's new export data. It keeps everything before and after the bytecode, writes the new memory size and disk size into the two size fields, and puts the new bytecode between them. A function whose new export data is identical to the original is left out entirely, so recompiling unchanged code has no effect on the package.

[`upk.save_package`](../upk.py) then writes the package with the new export data, names and imports. [package-format.md](package-format.md#how-tauscript-writes-a-package) describes this step.

## Adding new functions

```
new function Class.Name like Class.StockFunction {
    ...
}
```

The compiler adds the function to the class, then compiles the body like any other. `like` copies a stock function's parameters, names included, and whether it is static. Without `like` the function takes no parameters and is called on an instance. New functions can't declare local variables of their own. See `newfn.py`.

Call a static one as `Class'TAGame.PlayerController_TA'.Name(...)`.

### Network numbers

Every object in a package has a network number (NetIndex), and each new function, plus each of its parameters, needs an unused one. The compiler picks them. It never raises the package's count, because match servers run the stock files and a different count breaks the connection. So there is a limit, which you can read from your own game files:

```
python tas.py --game "C:\\...\\TAGame\\CookedPCConsole" room
velocityrlHelper room --game "C:\\...\\TAGame\\CookedPCConsole"
```

On build 261215.33795.537503:

| Package | Free | Count |
|---|---|---|
| TAGame | 2972 | 86321 |
| ProjectX | 766 | 19868 |
| Engine | 2472 | 33371 |

The free figure errs low. Compiling stops with an error if a package runs out.

## What the compiler can't do

- **Add new properties, local variables or parameters.** These are separate exports with their own layouts, so code can only use variables the function or class already declares. Struct literals, `new` initializer blocks and inline declarations reuse temporaries that the original code already declares.
- **Change a function's signature or flags.** Only the bytecode is replaced.
- **Compile structured control flow.** Write `if`, `while` and `for` as labels with `ifnot ... goto` and `goto`, the way the decompiler prints them.
