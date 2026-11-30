import re


class SyntaxErr(Exception):
    pass


PUNCT = sorted("""
>>>= >>> <<= >>= ... == != <= >= && || ^^ += -= *= /= @= $= ++ -- << >> ~= ** ?. :: -> ,
. ( ) [ ] { } ; : # @ < > + - * / % ! ~ & | ^ = $ ? '
""".split(), key=len, reverse=True)

_ident = re.compile(r'[A-Za-z_][A-Za-z0-9_]*')
_num = re.compile(r'-?(0[xX][0-9a-fA-F]+|\d+\.\d*(?:[eE][-+]?\d+)?|\d+[eE][-+]?\d+|\d+)([fFqQbBiIsS]?)')
_ws = re.compile(r'(\s+|//[^\n]*|/\*.*?\*/)', re.S)


class Tok:
    __slots__ = ('kind', 'val', 'pos', 'suffix')

    def __init__(self, kind, val, pos, suffix=''):
        self.kind, self.val, self.pos, self.suffix = kind, val, pos, suffix

    def __repr__(self):
        return f'{self.kind}:{self.val!r}'


def unescape(s):
    out = []
    i = 0
    while i < len(s):
        c = s[i]
        if c == '\\' and i + 1 < len(s):
            n = s[i + 1]
            if n == 'n':
                out.append('\n'); i += 2; continue
            if n == 't':
                out.append('\t'); i += 2; continue
            if n == 'r':
                out.append('\r'); i += 2; continue
            if n == '0':
                out.append('\0'); i += 2; continue
            if n == 'x':
                out.append(chr(int(s[i + 2:i + 4], 16))); i += 4; continue
            if n == 'u':
                out.append(chr(int(s[i + 2:i + 6], 16))); i += 6; continue
            out.append(n); i += 2; continue
        out.append(c)
        i += 1
    return ''.join(out)


def escape(s, quote='"'):
    out = []
    for ch in s:
        o = ord(ch)
        if ch == '\\' or ch == quote:
            out.append('\\' + ch)
        elif ch == '\n':
            out.append('\\n')
        elif ch == '\t':
            out.append('\\t')
        elif ch == '\r':
            out.append('\\r')
        elif o < 0x20 or o == 0x7f:
            out.append(f'\\x{o:02x}')
        elif o > 0xff:
            out.append(f'\\u{o:04x}')
        elif o > 0x7e:
            out.append(f'\\x{o:02x}')
        else:
            out.append(ch)
    return ''.join(out)


def tokenize(src):
    toks = []
    i = 0
    n = len(src)
    while i < n:
        m = _ws.match(src, i)
        if m:
            i = m.end()
            continue
        c = src[i]
        if c == '"' or (c in 'uU' and i + 1 < n and src[i + 1] == '"'):
            uni = c != '"'
            j = i + (2 if uni else 1)
            buf = []
            while j < n and src[j] != '"':
                if src[j] == '\\':
                    buf.append(src[j:j + 2]); j += 2
                else:
                    buf.append(src[j]); j += 1
            if j >= n:
                raise SyntaxErr(f'unterminated string at {i}')
            toks.append(Tok('ustr' if uni else 'str', unescape(''.join(buf)), i))
            i = j + 1
            continue
        if c == "'":
            j = src.index("'", i + 1)
            toks.append(Tok('name', unescape(src[i + 1:j]), i))
            i = j + 1
            continue
        if c.isdigit() or (c == '-' and i + 1 < n and src[i + 1].isdigit() and _prev_allows_neg(toks)):
            m = _num.match(src, i)
            if m:
                txt = m.group(1)
                suf = m.group(2).lower()
                neg = src[i] == '-'
                body = txt
                if body.lower().startswith('0x'):
                    v = int(body, 16)
                    kind = 'int'
                elif any(ch in body for ch in '.eE') and not body.lower().startswith('0x'):
                    v = float(body)
                    kind = 'float'
                else:
                    v = int(body)
                    kind = 'int'
                if suf == 'f':
                    kind = 'float'
                    v = float(v)
                if neg:
                    v = -v
                toks.append(Tok(kind, v, i, suf))
                i = m.end()
                continue
        m = _ident.match(src, i)
        if m:
            toks.append(Tok('id', m.group(0), i))
            i = m.end()
            continue
        for p in PUNCT:
            if src.startswith(p, i):
                toks.append(Tok('op', p, i))
                i += len(p)
                break
        else:
            raise SyntaxErr(f'bad character {c!r} at {i}')
    toks.append(Tok('eof', None, n))
    return toks


def _prev_allows_neg(toks):
    if not toks:
        return True
    t = toks[-1]
    if t.kind == 'id' and t.val.lower() in ('return', 'until', 'goto', 'defaultparm'):
        return True
    if t.kind in ('int', 'float', 'str', 'ustr', 'name', 'id'):
        return False
    return not (t.kind == 'op' and t.val in (')', ']'))
