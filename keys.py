"""Decryption keys used by Rocket League.

PACKAGE_KEY
    AES-256 key for the cooked packages (*.upk) in TAGame/CookedPCConsole.
    Each package encrypts the part of its header that starts at NameOffset and
    ends before the trailing garbage block. That part holds the name, import
    and export tables and the compressed chunk table. The cipher is AES-256 in
    ECB mode with no padding, and the encrypted length is rounded up to a
    multiple of 16 bytes. All nine script packages decrypt with this key.
"""

PACKAGE_KEY = bytes.fromhex(
    "c7df6b13252acc7147bb51c98ad7e34b"
    "7fe500b77fa5fab293e2f24e6b17e779"
)
