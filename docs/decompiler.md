# How the decompiler works

The decompiler turns a function's bytecode into `.tas` source that compiles back to exactly the same bytes. Its central design choice is that it never trusts its own output: every piece of source it prints is compiled and compared with the original bytes before it is used. The code is in [`decompiler.py`](../decompiler.py).

## 1. Loading the game

[`model.World`](../model.py) loads all nine script packages and indexes every export by its full path, such as `TAGame.Car_TA.SetLoadout`. It also builds a table of native functions keyed by native index. With that, an object reference in any package can be resolved to the object it names, even when the object lives in another package. Imports are matched to exports by path.

For any function, the model provides:

- Its bytecode, memory size and disk size
- Its flags, native index and operator precedence
- Its parameters, return value and local variables, with their types
- Its enclosing state and class, and each class's superclass chain

## 2. Decoding

[`bytecode.decode`](../bytecode.py) reads the bytecode into a tree of nodes using the operand layouts in [`opcodes.py`](../opcodes.py). Each node records its disk and memory offsets where it starts and ends. Decoding is exact: re-encoding the tree gives back the same bytes, and each node knows exactly which bytes it came from.

## 3. Labels

The decompiler collects every jump target in the function: `Jump`, `JumpIfNot`, `Iterator`, `Case` and the dynamic-array iterator. It gives each one a label named after its memory offset in hex, such as `L_0040`. Each label is printed before the statement that starts at that offset.

## 4. Printing statements

For each statement, the decompiler first tries the statement forms: `goto`, `ifnot ... goto`, `return`, `return implicit`, `case`, `defaultparm`, `foreach`, `iternext`, `iterpop` and `stop`. If none applies, it prints the statement as an expression followed by `;`.

## 5. Printing expressions

For each expression node, the decompiler builds a list of candidate texts, from the most readable to the least:

- Operators in infix, prefix or postfix form, with only the parentheses that precedence requires
- Function calls by name, with `_` for skipped optional arguments
- Member access such as `obj.Field`, `obj?.Field`, `default.Field` and `arr[i]`
- Literals, casts, `vect(...)`, `rot(...)` and object references

It then checks each candidate in order:

1. Parse the candidate text with the compiler, in the scope of the function being decompiled.
2. Assemble the result to bytes.
3. Compare those bytes with the node's original bytes.

The first candidate that matches is used. If none matches, the node is printed in **fallback form**, which is `#TokenName(operands...)`. The fallback form is checked the same way, first with skip sizes left for the compiler to compute (`_`) and then, if needed, with the exact skip values from the original.

Every printed expression has been checked against the original bytes, and the statement forms map directly to single tokens. As a result, the decompiled function as a whole compiles back to the original bytecode. `tas.py verify` confirms this for every function in a package.

Why would a readable candidate fail? Usually because the game's compiler made a choice that the readable form can't express. Examples include a wider integer encoding than needed, an unusual cast, an operator overload that resolves differently by type, or a reference that has to go through a specific import. The fallback form expresses all of these exactly.

## 6. References and names

An object reference is printed as `@Path.To.Object` only when that path resolves back to the same reference index in the package. Otherwise it is printed as a raw index, `@#123`. Names are printed as `'Name'`, with `#n` added when the name has a number suffix that can't be written as part of the text, for example `'Name'#3`.

## 7. Floats

A float is printed in the shortest decimal form that converts back to the exact same 32-bit value. NaN, infinity and negative zero are printed as `asfloat(0x........)` with the raw bits.

## 8. Function header

Above each function the decompiler prints comment lines with the function's declaration (flags, return type and parameters), its local variables, its flag bits, and its memory and disk sizes. These lines are for reference only, and the compiler ignores them.

```
// final simulated SetLoadout(out ClientLoadoutData Data)
// flags=0x420103 mem=242 disk=186
function Car_TA.SetLoadout
{
    ...
}
```

## Fallback rate

The share of nodes printed in fallback form ranges from under 1% (GFxUI) to about 9% (TAGame and OnlineSubsystemSteamworks). `tas.py verify` reports the exact count for each package. Each new readable form added to the decompiler lowers this rate without any risk to correctness, because it is only used when it reproduces the original bytes.
