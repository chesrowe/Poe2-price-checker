//! The game's data tables (`Data/Balance/*.datc64`): a row count, rows of a
//! fixed size, then (after eight `0xBB` bytes) the variable part that
//! strings and lists point into.
//!
//! ```text
//! u32 rows, { row_size bytes }[rows], BB BB BB BB BB BB BB BB, variable data
//! ```
//!
//! In a row: a string is a u64 offset into the variable part (UTF-16LE, to
//! a 0 code unit); a list is a u64 count and a u64 offset; a reference to a
//! row of another table is 16 bytes, the first 8 its row number
//! (`0xFEFE…` for none). GGG publishes no layout: `crate::tables` names the
//! columns it reads and checks known rows before trusting them.

use crate::Error;

const MAGIC: [u8; 8] = [0xBB; 8];
/// A reference to no row.
const NULL_ROW: u64 = 0xFEFE_FEFE_FEFE_FEFE;

pub struct Dat {
    name: String,
    bytes: Vec<u8>,
    rows: usize,
    row_size: usize,
    /// Where the variable part (its magic) starts.
    var: usize,
}

impl Dat {
    /// `name` is for errors (`worldareas`).
    pub fn parse(bytes: Vec<u8>, name: &str) -> Result<Dat, Error> {
        let bad = |what: &str| Error::Format(format!("{name}: {what}"));
        let rows = u32::from_le_bytes(
            bytes
                .get(..4)
                .ok_or_else(|| bad("shorter than its row count"))?
                .try_into()
                .unwrap(),
        ) as usize;
        // Rows may hold eight 0xBB bytes too: the variable part starts at the
        // first match the rows fill evenly.
        let mut matches = bytes
            .windows(8)
            .enumerate()
            .skip(4)
            .filter(|(_, w)| *w == MAGIC)
            .map(|(i, _)| i)
            .peekable();
        if matches.peek().is_none() {
            return Err(bad("no variable part"));
        }
        let var = matches
            .find(|&i| rows == 0 || (i - 4) % rows == 0)
            .ok_or_else(|| bad("rows don't fill the fixed part evenly"))?;
        let row_size = (var - 4).checked_div(rows).unwrap_or(0);
        // Rows of no bytes: a damaged count, which would size lists from it.
        if rows > 0 && row_size == 0 {
            return Err(bad("rows of no size"));
        }
        Ok(Dat {
            name: name.to_owned(),
            bytes,
            rows,
            row_size,
            var,
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn rows(&self) -> usize {
        self.rows
    }

    pub fn row_size(&self) -> usize {
        self.row_size
    }

    fn field(&self, row: usize, col: usize, len: usize) -> Result<&[u8], Error> {
        if row >= self.rows || col + len > self.row_size {
            return Err(Error::Format(format!(
                "{}: no field at row {row}, byte {col} (rows are {} bytes)",
                self.name, self.row_size
            )));
        }
        let at = 4 + row * self.row_size + col;
        Ok(&self.bytes[at..at + len])
    }

    pub fn u8(&self, row: usize, col: usize) -> Result<u8, Error> {
        Ok(self.field(row, col, 1)?[0])
    }

    pub fn bool(&self, row: usize, col: usize) -> Result<bool, Error> {
        Ok(self.u8(row, col)? != 0)
    }

    pub fn i32(&self, row: usize, col: usize) -> Result<i32, Error> {
        Ok(i32::from_le_bytes(
            self.field(row, col, 4)?.try_into().unwrap(),
        ))
    }

    pub fn u64(&self, row: usize, col: usize) -> Result<u64, Error> {
        Ok(u64::from_le_bytes(
            self.field(row, col, 8)?.try_into().unwrap(),
        ))
    }

    /// The row of another table this field names; `None` for no row.
    pub fn row_ref(&self, row: usize, col: usize) -> Result<Option<usize>, Error> {
        let r = self.u64(row, col)?;
        Ok((r != NULL_ROW).then_some(r as usize))
    }

    /// A string field; an offset outside the variable part is an error
    /// (the column isn't a string, or the layout changed).
    pub fn string(&self, row: usize, col: usize) -> Result<String, Error> {
        let offset = self.u64(row, col)? as usize;
        let start = self
            .var
            .checked_add(offset)
            .filter(|&s| offset >= MAGIC.len() && s <= self.bytes.len())
            .ok_or_else(|| {
                Error::Format(format!(
                    "{}: row {row}, byte {col} isn't a string",
                    self.name
                ))
            })?;
        let units: Vec<u16> = self.bytes[start..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .take_while(|&u| u != 0)
            .collect();
        Ok(String::from_utf16_lossy(&units))
    }

    /// A list of references to rows of another table.
    pub fn row_refs(&self, row: usize, col: usize) -> Result<Vec<usize>, Error> {
        let count = self.u64(row, col)? as usize;
        let offset = self.u64(row, col + 8)? as usize;
        let start = self.var.checked_add(offset);
        let end = count
            .checked_mul(16)
            .and_then(|len| start?.checked_add(len));
        let (Some(start), Some(end)) = (start, end) else {
            return Err(self.not_a_list(row, col));
        };
        if end > self.bytes.len() {
            return Err(self.not_a_list(row, col));
        }
        Ok(self.bytes[start..end]
            .as_chunks::<16>()
            .0
            .iter()
            .map(|c| u64::from_le_bytes(c[..8].try_into().unwrap()))
            .filter(|&r| r != NULL_ROW)
            .map(|r| r as usize)
            .collect())
    }

    fn not_a_list(&self, row: usize, col: usize) -> Error {
        Error::Format(format!("{}: row {row}, byte {col} isn't a list", self.name))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Builds a table: each row is its fields' bytes, then the variable part
    /// (offsets in rows count from its magic, so the first string is at 8).
    pub(crate) fn table(rows: &[Vec<u8>], var: &[u8]) -> Vec<u8> {
        let mut out = (rows.len() as u32).to_le_bytes().to_vec();
        for r in rows {
            out.extend_from_slice(r);
        }
        out.extend_from_slice(&MAGIC);
        out.extend_from_slice(var);
        out
    }

    pub(crate) fn utf16(s: &str) -> Vec<u8> {
        let mut out: Vec<u8> = s.encode_utf16().flat_map(u16::to_le_bytes).collect();
        out.extend_from_slice(&[0, 0, 0, 0]);
        out
    }

    #[test]
    fn fields_strings_and_lists_read_back() {
        // var: "G1_4" at 8, then a list of two row refs.
        let mut var = utf16("G1_4");
        let list_at = 8 + var.len() as u64;
        var.extend_from_slice(&3u64.to_le_bytes());
        var.extend_from_slice(&[0; 8]);
        var.extend_from_slice(&NULL_ROW.to_le_bytes());
        var.extend_from_slice(&[0; 8]);
        let mut row = Vec::new();
        row.extend_from_slice(&8u64.to_le_bytes()); // 0: string
        row.extend_from_slice(&(-7i32).to_le_bytes()); // 8: i32
        row.push(1); // 12: bool
        row.extend_from_slice(&2u64.to_le_bytes()); // 13: list count
        row.extend_from_slice(&list_at.to_le_bytes()); // 21: list offset
        let dat = Dat::parse(table(&[row.clone(), row], &var), "t").unwrap();
        assert_eq!((dat.rows(), dat.row_size()), (2, 29));
        assert_eq!(dat.string(1, 0).unwrap(), "G1_4");
        assert_eq!(dat.i32(0, 8).unwrap(), -7);
        assert!(dat.bool(0, 12).unwrap());
        assert_eq!(
            dat.row_refs(0, 13).unwrap(),
            [3],
            "the null ref is left out"
        );
        // Out of the row, or not pointing into the variable part: errors.
        assert!(dat.i32(0, 27).is_err());
        assert!(dat.i32(2, 0).is_err());
        assert!(dat.string(0, 8).is_err());
    }

    #[test]
    fn broken_tables_are_refused() {
        assert!(Dat::parse(vec![1, 0], "t").is_err());
        assert!(Dat::parse(vec![1, 0, 0, 0, 5, 5, 5], "t").is_err());
        // Two rows in 5 bytes don't divide.
        let bytes = table(&[vec![1, 2, 3, 4, 5]], &[]);
        let mut two = bytes.clone();
        two[0] = 2;
        assert!(Dat::parse(two, "t").is_err());
        assert_eq!(Dat::parse(bytes, "t").unwrap().row_size(), 5);
    }
}
