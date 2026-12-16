//! Stand-ins for the native code PoB's Lua expects from its runtime, given
//! to the driver as the global table `__poe2_pricer_native` (which it takes
//! and removes before PoB starts):
//!
//! - `deflate(data, gzip)` and `inflate(data)`: SimpleGraphic's `Deflate`
//!   and `Inflate` (zlib), which PoB uses for build codes and links.
//!
//! and PoB's `lua-utf8` module, put in `package.preload`: [`LUA_UTF8`], in
//! Lua (the calculations use it only to group digits in numbers).

use std::io::{Read, Write};

use flate2::Compression;
use flate2::read::{GzDecoder, ZlibDecoder};
use flate2::write::{GzEncoder, ZlibEncoder};
use mlua::{IntoLuaMulti, Lua, MultiValue};

/// The name of the global the driver takes them from.
pub const GLOBAL: &str = "__poe2_pricer_native";

/// The stand-in for PoB's `lua-utf8`.
pub const LUA_UTF8: &str = include_str!("lua_utf8.lua");

/// Puts the stand-ins in `GLOBAL` and `package.preload`.
pub fn install(lua: &Lua) -> mlua::Result<()> {
    let preload: mlua::Table = lua
        .globals()
        .get::<mlua::Table>("package")?
        .get("preload")?;
    let utf8 = lua
        .load(LUA_UTF8)
        .set_name("=lua-utf8 stand-in")
        .into_function()?;
    preload.set("lua-utf8", utf8)?;
    let t = lua.create_table()?;
    t.set(
        "deflate",
        lua.create_function(|lua, (data, gzip): (mlua::LuaString, Option<bool>)| {
            answer(lua, deflate(&data.as_bytes(), gzip.unwrap_or(false)))
        })?,
    )?;
    t.set(
        "inflate",
        lua.create_function(|lua, data: mlua::LuaString| answer(lua, inflate(&data.as_bytes())))?,
    )?;
    lua.globals().set(GLOBAL, t)
}

/// As SimpleGraphic answers: the bytes, or nil and why.
fn answer(lua: &Lua, result: std::io::Result<Vec<u8>>) -> mlua::Result<MultiValue> {
    match result {
        Ok(bytes) => lua.create_string(bytes)?.into_lua_multi(lua),
        Err(e) => (mlua::Value::Nil, e.to_string()).into_lua_multi(lua),
    }
}

/// zlib's format, or gzip's when `gzip`.
pub fn deflate(data: &[u8], gzip: bool) -> std::io::Result<Vec<u8>> {
    if gzip {
        let mut e = GzEncoder::new(Vec::new(), Compression::default());
        e.write_all(data)?;
        e.finish()
    } else {
        let mut e = ZlibEncoder::new(Vec::new(), Compression::default());
        e.write_all(data)?;
        e.finish()
    }
}

/// Either format, told by gzip's magic bytes; raw deflate isn't taken (as
/// SimpleGraphic's isn't).
pub fn inflate(data: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::new();
    if data.starts_with(&[0x1f, 0x8b]) {
        GzDecoder::new(data).read_to_end(&mut out)?;
    } else {
        ZlibDecoder::new(data).read_to_end(&mut out)?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_formats_go_there_and_back() {
        let text = b"<PathOfBuilding2><Build level=\"90\"/></PathOfBuilding2>";
        for gzip in [false, true] {
            let packed = deflate(text, gzip).unwrap();
            assert_eq!(packed.starts_with(&[0x1f, 0x8b]), gzip);
            assert_eq!(inflate(&packed).unwrap(), text);
        }
    }

    #[test]
    fn lua_gets_bytes_or_nil_and_a_reason() {
        let lua = Lua::new();
        install(&lua).unwrap();
        let ok: bool = lua
            .load(
                r#"
                local n = __poe2_pricer_native
                local s = "a\0b\255" .. string.rep("x", 1000)
                assert(n.inflate(n.deflate(s)) == s)
                assert(n.inflate(n.deflate(s, true)) == s)
                local none, why = n.inflate("not zlib")
                return none == nil and type(why) == "string"
                "#,
            )
            .eval()
            .unwrap();
        assert!(ok);
    }

    /// As lua-utf8 answers, where PoB's calculations ask (formatNumSep's
    /// digit grouping, with a separator of one byte or several).
    #[test]
    fn lua_utf8_counts_characters() {
        let lua = Lua::new();
        install(&lua).unwrap();
        lua.load(
            r#"
            local u = require("lua-utf8")
            assert(u.reverse("ab\u{00A0}c") == "c\u{00A0}ba")
            assert(u.len("1\u{2009}234") == 5)
            assert(u.sub("\u{2009}234", 2) == "234")
            assert(u.sub("h\u{e9}llo", 2, 3) == "\u{e9}l")
            assert(u.sub("h\u{e9}llo", -2) == "lo")
            local a, b = u.find("12\u{2009}345", "\u{2009}", 1, true)
            assert(a == 3 and b == 3, tostring(a) .. " " .. tostring(b))
            assert(u.find("\u{2009}345", "\u{2009}", 1, 2) == 1)
            -- formatNumSep's own steps, with a thin space between groups.
            local sep = u.reverse("\u{2009}")
            local n = u.reverse((u.gsub(u.reverse("1234567"), "(%d%d%d)", "%1" .. sep)))
            assert(n == "1\u{2009}234\u{2009}567", n)
            local n2 = u.reverse((u.gsub(u.reverse("123456"), "(%d%d%d)", "%1" .. sep)))
            assert(u.find(n2, sep, 1, 2) == 1)
            assert(u.sub(n2, 2) == "123\u{2009}456")
            assert(not pcall(u.match, "\u{e9}", "\u{e9}"))
            "#,
        )
        .exec()
        .unwrap();
    }
}
