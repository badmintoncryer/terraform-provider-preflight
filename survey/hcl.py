"""Just enough HCL to edit the text of other people's configurations: finds top-level blocks and attributes. Does not evaluate anything."""
import re


def skip(s, i):
    """The position after the string, comment or heredoc that starts at i, or i when none does"""
    if s[i] == '"':
        i += 1
        while i < len(s) and s[i] != '"':
            if s[i] == '\\':
                i += 2
            elif s.startswith('$${', i) or s.startswith('%%{', i):
                i += 3
            elif s.startswith('${', i) or s.startswith('%{', i):
                i = close(s, i + 1)
            elif s[i] == '\n':
                return i
            else:
                i += 1
        return i + 1
    if s[i] == '#' or s.startswith('//', i):
        j = s.find('\n', i)
        return len(s) if j < 0 else j
    if s.startswith('/*', i):
        j = s.find('*/', i)
        return len(s) if j < 0 else j + 2
    if s.startswith('<<', i):
        m = re.match(r'<<-?([A-Za-z_][\w-]*)[^\n]*\n', s[i:])
        if m:
            e = re.compile(r'^[ \t]*' + re.escape(m[1]) + r'[ \t]*$', re.M).search(s, i + m.end())
            return e.end() if e else len(s)
    return i


def close(s, i):
    """The position after the bracket that closes the one at i"""
    depth = 0
    while i < len(s):
        j = skip(s, i)
        if j > i:
            i = j
            continue
        if s[i] in '{[(':
            depth += 1
        elif s[i] in '}])':
            depth -= 1
            if depth == 0:
                return i + 1
        i += 1
    return i


def items(s):
    """(kind, labels, start, body start, body end, end) of every block, and ('=', [name], start, value start, value end, end) of every attribute"""
    i, out = 0, []
    while i < len(s):
        if s[i].isspace():
            i += 1
            continue
        if s[i] != '"' and skip(s, i) > i:
            i = skip(s, i)
            continue
        m = re.compile(r'"?([A-Za-z_][\w.-]*)"?((?:[ \t]+(?:"[^"\n]*"|[A-Za-z_][\w-]*))*)[ \t]*(\{|=(?!=)|:)').match(s, i)
        if not m:
            i += 1
            continue
        if m[3] == '{':
            e = close(s, m.end() - 1)
            out.append((m[1], re.findall(r'"([^"]*)"|([A-Za-z_][\w-]*)', m[2]) and [a or b for a, b in re.findall(r'"([^"]*)"|([A-Za-z_][\w-]*)', m[2])], i, m.end(), e - 1, e))
            i = e
        else:
            v = j = m.end()
            while j < len(s) and s[j] != '\n':
                k = skip(s, j)
                if k > j:
                    j = k
                elif s[j] in '{[(':
                    j = close(s, j)
                elif s[j] in '}])':
                    break
                else:
                    j += 1
            out.append(('=', [m[1]], i, v, j, j))
            i = max(j, i + 1)
    return out


def attrs(s):
    return {l[0]: s[a:b].strip() for k, l, _, a, b, _ in items(s) if k == '='}


def drop(s, test):
    """s without the blocks and attributes for which test(kind, labels, body) holds"""
    for k, l, a, b, e, z in reversed(items(s)):
        if test(k, l or [], s[b:e]):
            s = s[:a] + s[z:]
    return s


def replace(s, f):
    """Passes every block body through f(kind, labels, body), which gives the new body or None"""
    for k, l, a, b, e, z in reversed(items(s)):
        if k != '=':
            n = f(k, l or [], s[b:e])
            if n is not None:
                s = s[:b] + n + s[e:]
    return s
