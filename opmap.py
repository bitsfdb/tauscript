import collections
import json
from bytecode import decode
from opcodes import TOKENS, ARRAY_OPS, EXT_NATIVE_FIRST, FIRST_NATIVE
from compiler import CAST_STD
from model import FUNC_Operator, FUNC_PreOperator, CPF_OutParm, CPF_OptionalParm

STOCK_UE3 = {
    'LocalVariable': 0x00, 'InstanceVariable': 0x01, 'DefaultVariable': 0x02, 'StateVariable': 0x03,
    'Return': 0x04, 'Switch': 0x05, 'Jump': 0x06, 'JumpIfNot': 0x07, 'Stop': 0x08, 'Assert': 0x09,
    'Case': 0x0A, 'Nothing': 0x0B, 'LabelTable': 0x0C, 'GotoLabel': 0x0D, 'EatReturnValue': 0x0E,
    'Let': 0x0F, 'DynArrayElement': 0x10, 'New': 0x11, 'ClassContext': 0x12, 'MetaCast': 0x13,
    'LetBool': 0x14, 'EndParmValue': 0x15, 'EndFunctionParms': 0x16, 'Self': 0x17, 'Skip': 0x18,
    'Context': 0x19, 'ArrayElement': 0x1A, 'VirtualFunction': 0x1B, 'FinalFunction': 0x1C,
    'IntConst': 0x1D, 'FloatConst': 0x1E, 'StringConst': 0x1F, 'ObjectConst': 0x20, 'NameConst': 0x21,
    'RotationConst': 0x22, 'VectorConst': 0x23, 'ByteConst': 0x24, 'IntZero': 0x25, 'IntOne': 0x26,
    'True': 0x27, 'False': 0x28, 'NativeParm': 0x29, 'NoObject': 0x2A, 'IntConstByte': 0x2C,
    'BoolVariable': 0x2D, 'DynamicCast': 0x2E, 'Iterator': 0x2F, 'IteratorPop': 0x30, 'IteratorNext': 0x31,
    'StructCmpEq': 0x32, 'StructCmpNe': 0x33, 'UnicodeStringConst': 0x34, 'StructMember': 0x35,
    'GlobalFunction': 0x37, 'PrimitiveCast': 0x38, 'ReturnNothing': 0x3A, 'EqualEqual_DelDel': 0x3B,
    'NotEqual_DelDel': 0x3C, 'EqualEqual_DelFunc': 0x3D, 'NotEqual_DelFunc': 0x3E, 'EmptyDelegate': 0x3F,
    'DelegateFunction': 0x42, 'DelegateProperty': 0x43, 'LetDelegate': 0x44, 'Conditional': 0x45,
    'LocalOutVariable': 0x48, 'DefaultParmValue': 0x49, 'EmptyParmValue': 0x4A, 'InstanceDelegate': 0x4B,
    'InterfaceContext': 0x51, 'InterfaceCast': 0x52, 'EndOfScript': 0x53, 'DynArray': None,
}

OPERAND_DOC = {
    'E': 'expr', 'R': 'objref', 'N': 'name', 'B': 'u8', 'W': 'u16', 'S': 'u16 skip', 'J': 'u16 target',
    'I': 'i32', 'F': 'f32', 'Q': 'i64', 'Z': 'cstr', 'U': 'wstr', 'P': 'args..0x16', 'T': '0x16',
    'V': '0x15', 'C': 'u16 next [expr]', 'L': 'labels', 'D': 'u8 subop + ...',
}

RL_NOTES = {
    'Context': 'RL adds a leading u8 flag (1 = printed as ?. safe access); R = field property on reads, 0 on writes/closure captures',
    'ClassContext': 'same extra leading flag byte as Context',
    'RValue': 'RL-only. Wraps a member-access chain that dereferences an object (Context) when its value is read',
    'StructMember': 'second u8 is 1 when the member is written (assignment target / out arg)',
    'DynArray': 'RL-only. All dynamic-array intrinsics moved under one token with a sub-op byte (see ARRAY_OPS)',
    'StructInit': 'RL-only. Struct literal: init statements until 0x16, then the temp variable',
    'ObjectInit': 'RL-only. new-with-initializer block: temp, new-expr, skip, statements..0x16',
    'LocalDecl': 'RL-only. Inline local declaration: initializer (or Nothing), variable',
    'NoneCoalesce': 'RL-only. a ?? b: temp local, a, skip, b',
    'TempResult': 'RL-only. Stores a call result in a temp local so an array op can be applied to it',
    'StrLen': 'RL-only intrinsic: string length',
    'StructSerialize': 'RL-only: struct -> JSON/string serialization',
    'StateStub': 'RL-only: class-level stub for a function that only exists in states',
    'EventAdd': 'RL-only: multicast event subscribe (+=)',
    'EventRemove': 'RL-only: multicast event unsubscribe (-=)',
    'EventAddOnce': 'RL-only: event subscribe variant (inferred: one-shot)',
    'ForEachRef': 'RL-only: foreach-by-reference wrapper around an array iterator',
    'QWordConst': 'RL-only: 64-bit unsigned literal', 'SQWordConst': 'RL-only: 64-bit signed literal',
}


def usage_counts(world):
    tok = collections.Counter()
    sub = collections.Counter()
    nat = collections.Counter()
    casts = collections.Counter()

    def walk(n):
        if n.native is not None:
            nat[n.native] += 1
        else:
            tok[n.tok] += 1
            if n.tok == 0x57:
                sub[n.sub] += 1
            if n.tok == 0x38:
                casts[n.ops[0][1]] += 1
        for c in n.children():
            walk(c)

    nfuncs = 0
    for pk in world.pkgs.values():
        for e in pk.exports:
            if pk.obj_class(e.index) not in ('Function', 'State'):
                continue
            f = world._export_obj(pk, e.index)
            st = world.struct(f)
            if not st or not st.script_disk:
                continue
            nfuncs += 1
            for s in decode(world.script(f))[0]:
                walk(s)
    return tok, sub, nat, casts, nfuncs


def build(world):
    tok, sub, nat, casts, nfuncs = usage_counts(world)
    tokens = []
    for k in range(0x70):
        if k in TOKENS:
            nm, lay = TOKENS[k]
            stock = STOCK_UE3.get(nm)
            tokens.append({'op': k, 'name': nm, 'layout': lay,
                           'operands': [OPERAND_DOC[c] for c in lay],
                           'stock_ue3': stock, 'remapped': stock is not None and stock != k,
                           'rl_only': nm not in STOCK_UE3, 'uses': tok[k], 'note': RL_NOTES.get(nm, '')})
        else:
            tokens.append({'op': k, 'name': None, 'uses': tok[k]})
    arr = [{'sub': k, 'name': v[0], 'layout': v[1], 'operands': [OPERAND_DOC[c] for c in v[1]],
            'uses': sub[k]} for k, v in sorted(ARRAY_OPS.items())]
    cast = [{'code': k, 'from': v[0], 'to': v[1], 'uses': casts[k]} for k, v in sorted(CAST_STD.items())]
    natives = []
    for idx, f in sorted(world.natives.items()):
        st = world.struct(f)
        params, ret = world.func_params(f)
        sig = []
        for p in params:
            pi = world.prop(p)
            q = ('optional ' if pi.flags & CPF_OptionalParm else '') + ('out ' if pi.flags & CPF_OutParm else '')
            sig.append(f'{q}{world.type_name(p)} {p.name}')
        enc = f'{idx:02X}' if idx >= FIRST_NATIVE and idx < 0x100 else f'{EXT_NATIVE_FIRST | (idx >> 8):02X} {idx & 0xFF:02X}'
        natives.append({'index': idx, 'encoding': enc, 'function': f.pkg.obj_path(f.index),
                        'friendly': st.friendly, 'operator': bool(st.func_flags & FUNC_Operator),
                        'preoperator': bool(st.func_flags & FUNC_PreOperator), 'precedence': st.precedence,
                        'returns': world.type_name(ret) if ret is not None else 'void',
                        'params': sig, 'uses': nat[idx]})
    return {'game': 'Rocket League', 'engine': 'UE3 build 868 / licensee 34 / EngineVersion 10897',
            'functions_scanned': nfuncs,
            'encoding': {'tokens': '0x00-0x6F', 'extended_native': '0x70-0x7F + u8 => index ((op&0xF)<<8)|u8',
                         'native': '0x80-0xFF => native index = op', 'end_of_script': '0x4C',
                         'objref_disk_bytes': 4, 'objref_mem_bytes': 8,
                         'jump_targets': 'memory offsets (objrefs count 8)'},
            'tokens': tokens, 'array_ops': arr, 'casts': cast, 'natives': natives}


def to_markdown(m):
    L = []
    L.append('# Rocket League UnrealScript opcode map\n')
    L.append(f"Engine: {m['engine']}. Generated from the installed packages; "
             f"{m['functions_scanned']} functions/states decoded.\n")
    L.append('## Encoding\n')
    for k, v in m['encoding'].items():
        L.append(f'- **{k}**: {v}')
    L.append('\n## Expression tokens (0x00-0x6F)\n')
    L.append('| Op | Name | Operands | Stock UE3 | Uses | Notes |')
    L.append('|---|---|---|---|---|---|')
    for t in m['tokens']:
        if t['name'] is None:
            L.append(f"| 0x{t['op']:02X} | *(unused)* | | | {t['uses']} | not emitted by any shipped function |")
            continue
        stock = 'RL-only' if t['rl_only'] else (f"0x{t['stock_ue3']:02X}" if t['stock_ue3'] is not None else '')
        if t['remapped']:
            stock += ' (moved)'
        note = t['note']
        if t['uses'] == 0 and t['name'] not in ('EndParmValue', 'EndFunctionParms'):
            note = (note + '; ' if note else '') + 'never emitted in shipped code - layout taken from stock UE3, unverified'
        L.append(f"| 0x{t['op']:02X} | {t['name']} | {', '.join(t['operands'])} | {stock} | {t['uses']} | {note} |")
    L.append('\n## 0x57 dynamic-array sub-ops\n')
    L.append('| Sub | Name | Operands | Uses |')
    L.append('|---|---|---|---|')
    for a in m['array_ops']:
        L.append(f"| 0x{a['sub']:02X} | {a['name']} | {', '.join(a['operands'])} | {a['uses']} |")
    L.append('\n## 0x38 primitive casts\n')
    L.append('| Code | From | To | Uses |')
    L.append('|---|---|---|---|')
    for c in m['casts']:
        L.append(f"| 0x{c['code']:02X} | {c['from']} | {c['to']} | {c['uses']} |")
    L.append('\n## Native functions\n')
    L.append('| Index | Bytes | Function | Op | Prec | Signature | Uses |')
    L.append('|---|---|---|---|---|---|---|')
    for n in m['natives']:
        op = n['friendly'] if n['operator'] else ''
        L.append(f"| {n['index']} (0x{n['index']:X}) | `{n['encoding']}` | {n['function']} | {op} | "
                 f"{n['precedence'] or ''} | {n['returns']} ({', '.join(n['params'])}) | {n['uses']} |")
    return '\n'.join(L) + '\n'


def write(world, json_path=None, md_path=None):
    m = build(world)
    if json_path:
        with open(json_path, 'w', encoding='utf-8') as f:
            json.dump(m, f, indent=1)
    if md_path:
        with open(md_path, 'w', encoding='utf-8') as f:
            f.write(to_markdown(m))
    return m
