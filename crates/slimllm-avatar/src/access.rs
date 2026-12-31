//! Reads numbers out of the binary part. Every offset and length is checked, so a broken file
//! gives an error instead of a crash.

use std::cell::Cell;

use crate::json::{Accessor, Root};
use crate::{Error, Result};

/// Numbers one file may unpack to, so a small file cannot ask for endless memory.
const MAX_NUMBERS: usize = 300_000_000;

pub struct Reader<'a> {
    root: &'a Root,
    bin: &'a [u8],
    left: Cell<usize>,
}

fn damaged(what: &str) -> Error {
    Error::new(format!("The file is damaged: {what}."))
}

fn component_bytes(kind: u32) -> Result<usize> {
    match kind {
        5120 | 5121 => Ok(1),
        5122 | 5123 => Ok(2),
        5125 | 5126 => Ok(4),
        _ => Err(damaged("unknown number type")),
    }
}

fn components(kind: &str) -> Result<usize> {
    match kind {
        "SCALAR" => Ok(1),
        "VEC2" => Ok(2),
        "VEC3" => Ok(3),
        "VEC4" => Ok(4),
        "MAT4" => Ok(16),
        _ => Err(damaged("unknown element type")),
    }
}

/// One number; `at` was checked by the caller.
fn number(data: &[u8], kind: u32, normalized: bool) -> f32 {
    let two = || [data[0], data[1]];
    let four = || [data[0], data[1], data[2], data[3]];
    let (value, full) = match kind {
        5120 => (f32::from(data[0] as i8), 127.0),
        5121 => (f32::from(data[0]), 255.0),
        5122 => (f32::from(i16::from_le_bytes(two())), 32767.0),
        5123 => (f32::from(u16::from_le_bytes(two())), 65535.0),
        5125 => (u32::from_le_bytes(four()) as f32, u32::MAX as f32),
        _ => return f32::from_le_bytes(four()),
    };
    if normalized {
        (value / full).max(-1.0)
    } else {
        value
    }
}

fn index(data: &[u8], kind: u32) -> Option<u32> {
    match kind {
        5121 => Some(u32::from(data[0])),
        5123 => Some(u32::from(u16::from_le_bytes([data[0], data[1]]))),
        5125 => Some(u32::from_le_bytes([data[0], data[1], data[2], data[3]])),
        _ => None,
    }
}

impl<'a> Reader<'a> {
    pub fn new(root: &'a Root, bin: &'a [u8]) -> Self {
        Self {
            root,
            bin,
            left: Cell::new(MAX_NUMBERS),
        }
    }

    pub fn view(&self, view: usize) -> Result<&'a [u8]> {
        let view = self.root.buffer_views.get(view);
        let view = view.ok_or_else(|| damaged("a missing data block"))?;
        if view.buffer != 0 {
            return Err(Error::new("The file keeps its data in other files."));
        }
        let end = view.byte_offset.checked_add(view.byte_length);
        end.and_then(|end| self.bin.get(view.byte_offset..end))
            .ok_or_else(|| damaged("a data block outside the file"))
    }

    /// `count` elements of `size` bytes, `stride` apart.
    fn elements(
        &self,
        view: usize,
        offset: usize,
        count: usize,
        size: usize,
        stride: Option<usize>,
    ) -> Result<impl Iterator<Item = &'a [u8]> + use<'a>> {
        let data = self.view(view)?;
        let stride = stride.filter(|s| *s > 0).unwrap_or(size);
        let end = match count {
            0 => Some(offset),
            n => (n - 1)
                .checked_mul(stride)
                .and_then(|x| x.checked_add(size))
                .and_then(|x| x.checked_add(offset)),
        };
        if stride < size || end.is_none_or(|end| end > data.len()) {
            return Err(damaged("data that runs past its block"));
        }
        Ok((0..count).map(move |i| {
            let at = offset + i * stride;
            &data[at..at + size]
        }))
    }

    fn accessor(&self, at: usize, wanted: &[usize]) -> Result<(&'a Accessor, usize)> {
        let accessor = self.root.accessors.get(at);
        let accessor = accessor.ok_or_else(|| damaged("a missing data list"))?;
        let n = components(&accessor.kind)?;
        if !wanted.contains(&n) {
            return Err(damaged("a data list of the wrong shape"));
        }
        let total = accessor.count.checked_mul(n);
        match total.and_then(|total| self.left.get().checked_sub(total)) {
            Some(left) => self.left.set(left),
            None => return Err(Error::new("The character is too big to show.")),
        }
        Ok((accessor, n))
    }

    fn stride(&self, view: usize) -> Option<usize> {
        self.root.buffer_views.get(view)?.byte_stride
    }

    /// The accessor's numbers, `N` for each element.
    pub fn floats<const N: usize>(&self, at: usize) -> Result<Vec<[f32; N]>> {
        let (accessor, n) = self.accessor(at, &[N])?;
        let kind = accessor.component_type;
        let width = component_bytes(kind)?;
        let read = |data: &[u8]| -> [f32; N] {
            std::array::from_fn(|i| {
                let value = number(&data[i * width..(i + 1) * width], kind, accessor.normalized);
                if value.is_finite() { value } else { 0.0 }
            })
        };
        let mut out = match accessor.buffer_view {
            Some(view) => {
                let (offset, count) = (accessor.byte_offset, accessor.count);
                self.elements(view, offset, count, n * width, self.stride(view))?
                    .map(read)
                    .collect()
            }
            None => vec![[0.0; N]; accessor.count],
        };
        if let Some(sparse) = &accessor.sparse {
            let kind = sparse.indices.component_type.unwrap_or(0);
            let size = component_bytes(kind)?;
            let (places, values) = (&sparse.indices, &sparse.values);
            let count = sparse.count;
            let places =
                self.elements(places.buffer_view, places.byte_offset, count, size, None)?;
            let values = self.elements(
                values.buffer_view,
                values.byte_offset,
                count,
                n * width,
                None,
            )?;
            for (place, value) in places.zip(values) {
                let place = index(place, kind).and_then(|i| out.get_mut(i as usize));
                *place.ok_or_else(|| damaged("a change to a point that does not exist"))? =
                    read(value);
            }
        }
        Ok(out)
    }

    /// Triangle corners.
    pub fn indices(&self, at: usize) -> Result<Vec<u32>> {
        let (accessor, _) = self.accessor(at, &[1])?;
        let kind = accessor.component_type;
        let width = component_bytes(kind)?;
        let Some(view) = accessor.buffer_view else {
            return Ok(vec![0; accessor.count]);
        };
        self.elements(view, accessor.byte_offset, accessor.count, width, None)?
            .map(|data| index(data, kind).ok_or_else(|| damaged("bad triangles")))
            .collect()
    }
}
