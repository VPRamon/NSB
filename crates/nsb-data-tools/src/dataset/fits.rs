// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! First binary table of a FITS file, as the published inputs use it.

use anyhow::{bail, ensure, Context, Result};

const BLOCK: usize = 2880;
const CARD: usize = 80;

#[derive(Debug)]
pub(super) struct FitsTable<'a> {
    cards: Vec<&'a str>,
    data: &'a [u8],
    pub(super) row_len: usize,
    pub(super) rows: usize,
}

impl<'a> FitsTable<'a> {
    pub(super) fn parse(bytes: &'a [u8]) -> Result<Self> {
        let (_, primary_end) = read_header(bytes, 0)?;
        let (cards, data_offset) = read_header(bytes, primary_end)?;
        if header_value(&cards, "XTENSION")? != "BINTABLE" {
            bail!("FITS extension is not BINTABLE");
        }
        let row_len = header_value(&cards, "NAXIS1")?.parse()?;
        let rows = header_value(&cards, "NAXIS2")?.parse()?;
        let data = usize::checked_mul(row_len, rows)
            .and_then(|length| data_offset.checked_add(length))
            .and_then(|end| bytes.get(data_offset..end))
            .context("truncated FITS table")?;
        Ok(Self {
            cards,
            data,
            row_len,
            rows,
        })
    }

    /// Fails unless column `number`, counted from one, has this name, format and unit.
    pub(super) fn require_column(&self, number: usize, expected: [&str; 3]) -> Result<()> {
        for (key, expected) in ["TTYPE", "TFORM", "TUNIT"].into_iter().zip(expected) {
            let key = format!("{key}{number}");
            let found = header_value(&self.cards, &key)?;
            ensure!(found == expected, "{key} is {found:?}, not {expected:?}");
        }
        Ok(())
    }

    pub(super) fn row(&self, index: usize) -> Result<&'a [u8]> {
        if index >= self.rows {
            bail!("FITS row {index} is out of bounds");
        }
        Ok(&self.data[index * self.row_len..(index + 1) * self.row_len])
    }
}

/// Cards of the header at `start`, and where the next block begins.
fn read_header(bytes: &[u8], start: usize) -> Result<(Vec<&str>, usize)> {
    let mut cards = Vec::new();
    let mut offset = start;
    loop {
        let card = bytes
            .get(offset..offset + CARD)
            .context("truncated FITS header")?;
        let card = std::str::from_utf8(card)?;
        offset += CARD;
        if card.starts_with("END     ") {
            return Ok((cards, offset.div_ceil(BLOCK) * BLOCK));
        }
        cards.push(card);
    }
}

/// Value of a card, without quotes, padding or comment.
fn header_value<'a>(cards: &[&'a str], key: &str) -> Result<&'a str> {
    let card = cards
        .iter()
        .find(|card| card.get(..8).is_some_and(|field| field.trim() == key))
        .with_context(|| format!("FITS header is missing {key}"))?;
    let value = card.get(10..).context("malformed FITS card")?;
    let value = value.split('/').next().unwrap_or_default();
    Ok(value.trim().trim_matches('\'').trim())
}

pub(super) fn be_i32(row: &[u8], offset: usize) -> Result<i32> {
    Ok(i32::from_be_bytes(field(row, offset)?))
}

pub(super) fn be_f32(row: &[u8], offset: usize) -> Result<f32> {
    Ok(f32::from_be_bytes(field(row, offset)?))
}

pub(super) fn be_f64(row: &[u8], offset: usize) -> Result<f64> {
    Ok(f64::from_be_bytes(field(row, offset)?))
}

fn field<const N: usize>(row: &[u8], offset: usize) -> Result<[u8; N]> {
    Ok(row
        .get(offset..offset + N)
        .context("truncated FITS field")?
        .try_into()?)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub(in crate::dataset) const DATA_OFFSET: usize = BLOCK * 2;

    /// A file with one table of zeros, `cards` in its header.
    pub(in crate::dataset) fn table(row_len: usize, rows: usize, cards: &[&str]) -> Vec<u8> {
        let mut bytes = Vec::new();
        let sizes = [format!("NAXIS1  = {row_len}"), format!("NAXIS2  = {rows}")];
        let sizes = sizes.iter().map(String::as_str);
        let extension: Vec<&str> = std::iter::once("XTENSION= 'BINTABLE'")
            .chain(sizes)
            .chain(cards.iter().copied())
            .collect();
        for header in [&["SIMPLE  = T"][..], &extension] {
            for card in header.iter().chain(&["END     "]) {
                assert!(card.len() <= CARD);
                bytes.extend_from_slice(format!("{card:<CARD$}").as_bytes());
            }
            bytes.resize(bytes.len().div_ceil(BLOCK) * BLOCK, b' ');
        }
        assert_eq!(bytes.len(), DATA_OFFSET);
        bytes.resize(DATA_OFFSET + row_len * rows, 0);
        bytes
    }

    #[test]
    fn a_table_is_read_and_a_damaged_one_is_rejected() {
        let cards = [
            "TTYPE1  = 'FLUX    '           /Label for column 1",
            "TFORM1  = 'E       '",
            "TUNIT1  = 'FLAM    '",
        ];
        let mut bytes = table(4, 2, &cards);
        bytes[DATA_OFFSET + 4..].copy_from_slice(&1.5_f32.to_be_bytes());
        let parsed = FitsTable::parse(&bytes).unwrap();
        assert_eq!((parsed.row_len, parsed.rows), (4, 2));
        assert_eq!(be_f32(parsed.row(1).unwrap(), 0).unwrap(), 1.5);
        assert!(parsed.row(2).is_err());
        assert!(be_f64(parsed.row(1).unwrap(), 0).is_err());
        parsed.require_column(1, ["FLUX", "E", "FLAM"]).unwrap();
        assert!(parsed.require_column(1, ["FLUX", "E", "JY"]).is_err());
        assert!(parsed.require_column(2, ["FLUX", "E", "FLAM"]).is_err());

        assert!(FitsTable::parse(&[]).is_err());
        assert!(FitsTable::parse(&bytes[..bytes.len() - 1]).is_err());
        let image = String::from_utf8_lossy(&bytes).replace("BINTABLE", "IMAGE   ");
        assert!(FitsTable::parse(image.as_bytes()).is_err());
    }
}
