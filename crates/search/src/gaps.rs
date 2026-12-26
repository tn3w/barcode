use anyhow::{Context, Result, ensure};
use database::{read_varint, write_varint};

pub fn encode(bytes: &mut Vec<u8>, numbers: &[u32], end: u32) {
    write_varint(bytes, numbers.len() as u64);
    let width = width(numbers.len(), end);
    let mut bits = Bits::default();
    let mut next = 0;

    for number in numbers {
        let gap = number - next;
        next = number + 1;
        (0..gap >> width).for_each(|_| bits.push(bytes, true));
        bits.push(bytes, false);
        for position in 0..width {
            bits.push(bytes, gap >> position & 1 == 1);
        }
    }
    bits.finish(bytes);
}

pub fn decode(bytes: &mut &[u8], end: u32) -> Result<Vec<u32>> {
    let count = read_varint(bytes)? as usize;
    let width = width(count, end);
    let mut position = 0;
    let mut read = || {
        let byte = bytes.get(position / 8).context("list ends too early")?;
        let bit = byte >> (position % 8) & 1 == 1;
        position += 1;
        anyhow::Ok(bit)
    };
    let mut numbers = Vec::with_capacity(count.min(end as usize));
    let mut next = 0;

    for _ in 0..count {
        let mut gap = 0u64;
        while read()? {
            gap += 1 << width;
            ensure!(gap < u64::from(end), "wrong number");
        }
        for position in 0..width {
            gap |= u64::from(read()?) << position;
        }
        let number = next + gap;
        ensure!(number < u64::from(end), "wrong number");
        numbers.push(number as u32);
        next = number + 1;
    }
    *bytes = &bytes[position.div_ceil(8)..];
    Ok(numbers)
}

fn width(count: usize, end: u32) -> u32 {
    let gap = f64::from(end) / count.max(1) as f64;
    (gap * std::f64::consts::LN_2).log2().max(0.0) as u32
}

#[derive(Default)]
struct Bits {
    byte: u8,
    count: u32,
}

impl Bits {
    fn push(&mut self, bytes: &mut Vec<u8>, bit: bool) {
        self.byte |= u8::from(bit) << self.count;
        self.count += 1;
        if self.count == 8 {
            bytes.push(self.byte);
            *self = Self::default();
        }
    }

    fn finish(self, bytes: &mut Vec<u8>) {
        if self.count > 0 {
            bytes.push(self.byte);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_stay_the_same() {
        let every: Vec<u32> = (0..1000).collect();
        let some: Vec<u32> = (0..1000).filter(|number| number % 7 == 3).collect();
        let lists = [vec![], vec![999], vec![0, 1, 500], some, every];
        let mut bytes = Vec::new();
        lists.iter().for_each(|list| encode(&mut bytes, list, 1000));

        let mut rest = bytes.as_slice();
        for list in lists {
            assert_eq!(decode(&mut rest, 1000).unwrap(), list);
        }
        assert!(rest.is_empty());
        assert!(decode(&mut rest, 1000).is_err());

        let too_large = [&[1][..], &[0xff; 9999]].concat();
        assert!(decode(&mut too_large.as_slice(), 1000).is_err());
    }
}
