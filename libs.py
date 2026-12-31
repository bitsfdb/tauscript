"""Libraries built into velocityrlHelper.

A library is a folder libraries/<id> holding plugin.json and main.tas. It is off
until a plugin lists it in "dependencies". It adds new functions to the game, so
it never replaces one:

  "exports": [{"function": "HUDBase_TA.VrlLibLog", "like": "Class.StockFunction"}]

"like" is a stock function whose parameters the new one copies, names included.
"""
import struct

import model
from upk import Package, save_package

FUNC_DEFINED, FUNC_PRIVATE, FUNC_PUBLIC = 0x2, 0x40000, 0x20000


def add_functions(source, out, exports):
    """Write a copy of the package `source` to `out` with the (class, name, like) functions added."""
    pk = Package(source)
    paths = {pk.obj_path(e.index).lower(): e for e in pk.exports}
    # A new object needs a network number nothing else uses, below the package's
    # own count. The count itself must never change: servers run the stock file.
    used = set()
    for e in pk.exports:
        data = pk.export_data(e)[:96]
        used.update(struct.unpack_from('<i', data, at)[0] for at in range(len(data) - 3))
    count = struct.unpack_from('<3i', pk.data, pk._p_gens + 12 * (len(pk.generations) - 1))[2]
    free = (n for n in range(count - 1, 0, -1) if n not in used)

    added, changed, classes = [], {}, {}

    def add(template, outer, name, data):
        index = len(pk.exports) + len(added) + 1
        added.append(dict(class_index=template.class_index, super_index=0, outer=outer, name=name,
                          archetype=template.archetype, flags=template.flags,
                          export_flags=template.export_flags, package_flags=template.package_flags))
        changed[index] = data
        return index

    for cls_name, name, like in exports:
        cls = paths.get(cls_name.lower())
        template = paths.get(like.lower())
        if cls is None or pk.obj_class(cls.index) != 'Class':
            raise ValueError(f'{cls_name}: no such class in {source}')
        if template is None or pk.obj_class(template.index) != 'Function':
            raise ValueError(f'{like}: no such function to copy')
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
        own = [e for e in pk.exports if e.outer == cls.index and pk.obj_class(e.index) == 'Function']
        entries = [class_data.find(struct.pack('<iii', pk.find_name(e.name), 0, e.index)) for e in own]
        entries = [at for at in entries if at >= 0]
        if not entries:
            raise ValueError(f'{cls_name}: has no functions to add beside')
        first = min(entries)
        total = struct.unpack_from('<i', class_data, first - 4)[0]
        class_data[first:first] = struct.pack('<iii', ref, number, index)
        struct.pack_into('<i', class_data, first - 4, total + 1)
        struct.pack_into('<i', class_data, 16, index)

    changed.update({index: bytes(data) for index, data in classes.items()})
    pk.new_exports = added
    save_package(pk, out, changed)
