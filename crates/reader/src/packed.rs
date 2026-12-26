// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

const GROUP: usize = 128;

struct Group<T> {
    lowest: T,
    start: u32,
    width: u8,
}

pub struct Packed<T> {
    groups: Vec<Group<T>>,
    words: Vec<u64>,
    length: usize,
}

impl<T: Copy + Ord + Into<u128> + TryFrom<u128>> Packed<T> {
    pub fn new(values: &[T]) -> Packed<T> {
        let mut groups = Vec::with_capacity(values.len().div_ceil(GROUP));
        let (mut words, mut end) = (Vec::new(), 0usize);
        for group in values.chunks(GROUP) {
            let lowest = group.iter().copied().min().unwrap_or(group[0]);
            let excess = |value: &T| (*value).into() - lowest.into();
            let bits = group.iter().map(excess).fold(0, |bits, value| bits | value);
            let width = (u128::BITS - bits.leading_zeros()) as usize;
            groups.push(Group { lowest, start: end as u32, width: width as u8 });
            for value in group.iter().map(excess) {
                write(&mut words, end, value);
                end += width;
            }
        }
        words.resize(end.div_ceil(64) + 2, 0);
        words.shrink_to_fit();
        Packed { groups, words, length: values.len() }
    }

    pub fn get(&self, index: usize) -> Option<T> {
        if index >= self.length {
            return None;
        }
        let group = self.groups.get(index / GROUP)?;
        let width = usize::from(group.width);
        let excess = self.read(group.start as usize + index % GROUP * width, width);
        T::try_from(group.lowest.into() + excess).ok()
    }

    pub fn last_at_most(&self, limit: u128) -> Option<(usize, u128)> {
        let covering = self.groups.partition_point(|group| group.lowest.into() <= limit);
        let mut low = covering.checked_sub(1)? * GROUP;
        let mut high = (low + GROUP).min(self.length);
        while high - low > 1 {
            let middle = low.midpoint(high);
            if self.get(middle)?.into() <= limit { low = middle } else { high = middle }
        }
        Some((low, self.get(low)?.into()))
    }

    fn read(&self, position: usize, width: usize) -> u128 {
        let (word, shift) = (position / 64, position % 64);
        let part = |index| self.words.get(word + index).copied().map_or(0, u128::from);
        let mut value = (part(0) | part(1) << 64) >> shift;
        if shift + width > 128 {
            value |= part(2) << (128 - shift);
        }
        if width < 128 { value & ((1 << width) - 1) } else { value }
    }
}

fn write(words: &mut Vec<u64>, position: usize, value: u128) {
    let (word, shift) = (position / 64, position % 64);
    if words.len() < word + 3 {
        words.resize(word + 3, 0);
    }
    let low = value << shift;
    words[word] |= low as u64;
    words[word + 1] |= (low >> 64) as u64;
    if shift > 0 {
        words[word + 2] |= (value >> (128 - shift)) as u64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn random(count: usize, mask: u128) -> Vec<u128> {
        let mut state = 0x9e37_79b9_7f4a_7c15_f39c_c060_5ced_c834u128;
        let mut next = || {
            state ^= state << 29;
            state ^= state >> 51;
            state ^= state << 13;
            state & mask
        };
        (0..count).map(|_| next()).collect()
    }

    #[test]
    fn numbers_of_every_width_survive() {
        for width in 0..=128 {
            let mask = u128::MAX.checked_shr(128 - width).unwrap_or(0);
            let values = random(300, mask);
            let packed = Packed::new(&values);
            let unpacked: Vec<u128> = (0..300).map(|i| packed.get(i).unwrap()).collect();
            assert_eq!(unpacked, values, "{width} bits");
            assert_eq!(packed.get(300), None);
        }
    }

    #[test]
    fn search_matches_a_plain_one() {
        let mut keys: Vec<u32> = random(1000, 0xffff).iter().map(|&k| k as u32).collect();
        keys.sort_unstable();
        keys.dedup();
        let packed = Packed::new(&keys);
        for limit in 0..0x1_0000u32 {
            let index = keys.partition_point(|&key| key <= limit).checked_sub(1);
            let expected = index.map(|index| (index, u128::from(keys[index])));
            assert_eq!(packed.last_at_most(limit.into()), expected);
        }
        assert_eq!(Packed::<u32>::new(&[]).last_at_most(9), None);
        assert_eq!(Packed::<u32>::new(&[]).get(0), None);
    }
}
