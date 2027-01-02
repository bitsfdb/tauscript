"""Adding functions the game does not have.

  new function Class.Name like Class.StockFunction { ... }

`like` gives the new function the parameters of a stock one, names included.
Without it the function takes none. Each new function, and each of its
parameters, needs a network number (NetIndex) of its own, below the count the
package was cooked with. That count is never raised, because match servers run
the stock files, so `room` says how many numbers are left.
"""
import os
import re
import struct

import model
from upk import Package, save_package

_NEW = re.compile(r'^new\s+function\s+([A-Za-z0-9_]+\.[A-Za-z0-9_]+)(?:\s+like\s+([A-Za-z0-9_.]+))?\s*\{', re.M)


def new_units(src):
    return [(m[1], m[2]) for m in _NEW.finditer(src)]


FUNC_DEFINED, FUNC_PRIVATE, FUNC_PUBLIC = 0x2, 0x40000, 0x20000
# Takes no parameters and does nothing in the stock game.
PLAIN = 'HUDBase_TA.NotifyChatBannedPermanently'


def room(pk):
    """(count, free): the package's network numbers and the ones nothing uses.

    Errs low: any matching value near the start of an object counts as used.
    """
    used = set()
    for e in pk.exports:
        data = pk.export_data(e)[:96]
        used.update(struct.unpack_from('<i', data, at)[0] for at in range(len(data) - 3))
    count = struct.unpack_from('<3i', pk.data, pk._p_gens + 12 * (len(pk.generations) - 1))[2]
    return count, [n for n in range(count - 1, 0, -1) if n not in used]


def add_functions(source, out, exports):
    """Write a copy of the package `source` to `out` with the (class, name, like) functions added."""
    pk = Package(source)
    paths = {pk.obj_path(e.index).lower(): e for e in pk.exports}
    spare = room(pk)[1]
    needed = 0
    for _, _, like in exports:
        template = paths.get((like or PLAIN).lower())
        if template is None or pk.obj_class(template.index) != 'Function':
            raise ValueError(f'{like or PLAIN}: no such function to copy')
        needed += 1 + sum(1 for e in pk.exports if e.outer == template.index)
    if needed > len(spare):
        raise ValueError(f'{needed} network numbers needed, only {len(spare)} left in this package')
    free = iter(spare)

    added, changed, classes, maps = [], {}, {}, {}

    def add(template, outer, name, data):
        index = len(pk.exports) + len(added) + 1
        added.append(dict(class_index=template.class_index, super_index=0, outer=outer, name=name,
                          archetype=template.archetype, flags=template.flags,
                          export_flags=template.export_flags, package_flags=template.package_flags))
        changed[index] = data
        return index

    for cls_name, name, like in exports:
        cls = paths.get(cls_name.lower())
        template = paths.get((like or PLAIN).lower())
        if cls is None or pk.obj_class(cls.index) != 'Class':
            raise ValueError(f'{cls_name}: no such class in {source}')
        if f'{cls_name}.{name}'.lower() in paths:
            raise ValueError(f'{cls_name}.{name} already exists')
        if cls.index not in classes:
            classes[cls.index] = bytearray(pk.export_data(cls))
        class_data = classes[cls.index]
        if pk.find_name(name) is None:
            pk.add_name(name)
        ref, number = pk.name_ref(name)

        function = bytearray(pk.export_data(template))
        layout = model.parse_struct(pk, bytes(function), 'Function')
        params = []
        child = layout.children
        while child:
            params.append(pk.exports[child - 1])
            child = struct.unpack_from('<i', pk.export_data(params[-1]), 12)[0]
        # The function goes in first so its parameters know their outer.
        index = len(pk.exports) + len(added) + 1
        add(template, cls.index, name, None)
        following = 0
        for param in reversed(params):
            data = bytearray(pk.export_data(param))
            struct.pack_into('<i', data, 0, next(free))
            struct.pack_into('<i', data, 12, following)
            following = add(param, index, param.name, bytes(data))

        head = struct.unpack_from('<i', class_data, 16)[0]
        struct.pack_into('<i', function, 0, next(free))
        struct.pack_into('<i', function, 12, head)
        struct.pack_into('<i', function, 24, following)
        flags_at = layout.script_off + layout.script_disk + 3
        flags = struct.unpack_from('<Q', function, flags_at)[0]
        struct.pack_into('<Q', function, flags_at, (flags | FUNC_DEFINED | FUNC_PUBLIC) & ~FUNC_PRIVATE)
        function[-8:] = struct.pack('<ii', ref, number)
        changed[index] = bytes(function)

        # The class: newest function first in its list, and an entry in its name map.
        # Found once: a function added before this one already sits at the front.
        if cls.index not in maps:
            own = [e for e in pk.exports if e.outer == cls.index and pk.obj_class(e.index) == 'Function']
            entries = [class_data.find(struct.pack('<iii', pk.find_name(e.name), 0, e.index)) for e in own]
            entries = [at for at in entries if at >= 0]
            if not entries:
                raise ValueError(f'{cls_name}: has no functions to add beside')
            maps[cls.index] = min(entries)
        first = maps[cls.index]
        total = struct.unpack_from('<i', class_data, first - 4)[0]
        class_data[first:first] = struct.pack('<iii', ref, number, index)
        struct.pack_into('<i', class_data, first - 4, total + 1)
        struct.pack_into('<i', class_data, 16, index)

    changed.update({index: bytes(data) for index, data in classes.items()})
    pk.new_exports = added
    save_package(pk, out, changed)


def prepare(game, sources, scratch):
    """Add every `new function` in `sources` to copies of the game's packages.

    Returns ({package: patched copy}, {lower-case paths added}).
    """
    wanted = [(path, like) for src in sources for path, like in new_units(src)]
    if not wanted:
        return {}, set()
    stock = model.World(game)
    by_package, seen = {}, set()
    for path, like in wanted:
        cls, _, name = path.rpartition('.')
        if path.lower() in seen:
            raise ValueError(f'{path} is declared twice')
        seen.add(path.lower())
        found = next((short for short, pk in stock.pkgs.items() for e in pk.exports
                      if e.name.lower() == cls.lower() and pk.obj_class(e.index) == 'Class'
                      and len(pk.export_data(e)) > 16), None)
        if found is None:
            raise ValueError(f'{path}: no such class')
        by_package.setdefault(found, []).append((cls, name, like))
    replaced = {}
    for short, exports in by_package.items():
        replaced[short] = os.path.join(scratch, short + '.upk')
        add_functions(stock.pkgs[short].path, replaced[short], exports)
    return replaced, seen
