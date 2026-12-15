"""Checks a built poe2-pricer.exe runs on a PC without Rust or Visual Studio:
it may load only DLLs Windows itself has (no VCRUNTIME140.dll, no
MSVCP140.dll, no MinGW runtime), and its icon holds the sizes Windows asks
for at common scalings (16, 20, 24, 32, 40, 48, 64, 256 px).

    python scripts/check_exe.py target/release/poe2-pricer.exe

Reads the file only (its import table and icon resource); runs nothing.
Exits non-zero, saying why, if either doesn't hold.
"""
import struct
import sys
from pathlib import Path

# What a Windows 10/11 install has: system DLLs and the API sets.
SYSTEM = {
    "kernel32.dll", "user32.dll", "gdi32.dll", "advapi32.dll", "shell32.dll", "ole32.dll",
    "oleaut32.dll", "ws2_32.dll", "bcrypt.dll", "bcryptprimitives.dll", "crypt32.dll",
    "ntdll.dll", "comctl32.dll", "comdlg32.dll", "dwmapi.dll", "uxtheme.dll", "imm32.dll",
    "opengl32.dll", "secur32.dll", "shlwapi.dll", "userenv.dll", "uiautomationcore.dll",
    "propsys.dll", "dbghelp.dll", "winmm.dll", "version.dll", "iphlpapi.dll", "ncrypt.dll",
    "dxgi.dll", "d3d11.dll", "d3d12.dll", "d3dcompiler_47.dll", "msimg32.dll", "setupapi.dll",
    "hid.dll", "dinput8.dll", "xinput1_4.dll", "powrprof.dll", "netapi32.dll", "mswsock.dll",
    "rpcrt4.dll", "wininet.dll", "winhttp.dll", "dnsapi.dll", "msvcrt.dll", "ucrtbase.dll",
    "combase.dll", "shcore.dll", "ktmw32.dll", "winspool.drv", "windowscodecs.dll", "d2d1.dll", "dwrite.dll", "credui.dll",
}
NEEDED_ICON_SIZES = {16, 20, 24, 32, 40, 48, 64, 256}


class PE:
    def __init__(self, data: bytes):
        self.data = data
        if data[:2] != b"MZ":
            raise ValueError("not a PE file")
        pe = struct.unpack_from("<I", data, 0x3C)[0]
        if data[pe:pe + 4] != b"PE\0\0":
            raise ValueError("no PE header")
        sections, opt_size = struct.unpack_from("<H12xH", data, pe + 6)
        opt = pe + 24
        magic = struct.unpack_from("<H", data, opt)[0]
        dirs = opt + (112 if magic == 0x20B else 96)
        self.dirs = [struct.unpack_from("<II", data, dirs + 8 * i) for i in range(16)]
        self.sections = []
        at = opt + opt_size
        for i in range(sections):
            vsize, vaddr, rsize, raddr = struct.unpack_from("<IIII", data, at + 40 * i + 8)
            self.sections.append((vaddr, max(vsize, rsize), raddr))

    def offset(self, rva):
        for vaddr, size, raddr in self.sections:
            if vaddr <= rva < vaddr + size:
                return rva - vaddr + raddr
        raise ValueError(f"RVA {rva:#x} in no section")

    def cstr(self, rva):
        o = self.offset(rva)
        return self.data[o:self.data.index(b"\0", o)].decode("ascii", "replace")

    def imports(self):
        rva, _ = self.dirs[1]
        names = []
        if rva:
            o = self.offset(rva)
            while True:
                entry = struct.unpack_from("<IIIII", self.data, o)
                if not any(entry):
                    break
                names.append(self.cstr(entry[3]))
                o += 20
        rva, _ = self.dirs[13]  # delay-load imports
        if rva:
            o = self.offset(rva)
            while True:
                entry = struct.unpack_from("<8I", self.data, o)
                if not any(entry):
                    break
                names.append(self.cstr(entry[1]))
                o += 32
        return names

    def icon_sizes(self):
        """Every size in the exe's icon groups (RT_GROUP_ICON, type 14)."""
        rva, _ = self.dirs[2]
        if not rva:
            return set()
        base = self.offset(rva)

        def entries(o):
            named, ids = struct.unpack_from("<HH", self.data, o + 12)
            for i in range(named + ids):
                name, target = struct.unpack_from("<II", self.data, o + 16 + 8 * i)
                yield name, target

        sizes = set()
        for type_id, target in entries(base):
            if type_id != 14 or not target & 0x80000000:
                continue
            for _, t2 in entries(base + (target & 0x7FFFFFFF)):
                for _, t3 in entries(base + (t2 & 0x7FFFFFFF)):
                    data_rva, size = struct.unpack_from("<II", self.data, base + (t3 & 0x7FFFFFFF))
                    o = self.offset(data_rva)
                    count = struct.unpack_from("<H", self.data, o + 4)[0]
                    for i in range(count):
                        w = self.data[o + 6 + 14 * i]
                        sizes.add(256 if w == 0 else w)
        return sizes


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    exe = Path(sys.argv[1])
    pe = PE(exe.read_bytes())
    bad = []
    dlls = sorted({d.lower() for d in pe.imports()})
    for d in dlls:
        ok = d in SYSTEM or d.startswith(("api-ms-win-", "ext-ms-win-"))
        print(f"{'ok ' if ok else 'BAD'} imports {d}")
        if not ok:
            bad.append(d)
    sizes = pe.icon_sizes()
    missing = NEEDED_ICON_SIZES - sizes
    print(f"{'ok ' if not missing else 'BAD'} icon sizes {sorted(sizes)}"
          + (f"; missing {sorted(missing)}" if missing else ""))
    if missing:
        bad.append("icon")
    print("\nruns without Rust or Visual Studio, icon complete" if not bad else f"\n{len(bad)} wrong")
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
