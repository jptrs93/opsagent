//! Values of every record for the tests that compare two readers of the
//! same bytes. A sample is small and need not satisfy a law.
use std::{collections::BTreeMap, sync::Arc};

pub(crate) struct Source(u64);

impl Source {
    pub(crate) fn new(seed: &str) -> Self {
        Self(seed.bytes().fold(0x9e37_79b9_7f4a_7c15, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        }))
    }
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    pub(crate) fn below(&mut self, n: usize) -> usize {
        (self.next() >> 33) as usize % n
    }
}

pub(crate) trait Sample {
    fn sample(s: &mut Source) -> Self;
}

macro_rules! number {
    ($($ty:ty),+) => {$(
        impl Sample for $ty {
            fn sample(s: &mut Source) -> Self {
                [0, 1, 2, 127, <$ty>::MAX / 2, <$ty>::MAX][s.below(6)]
            }
        }
    )+};
}
number!(u8, u32, u64, i32, i64);
impl Sample for bool {
    fn sample(s: &mut Source) -> Self {
        s.below(2) == 1
    }
}
impl Sample for f64 {
    fn sample(s: &mut Source) -> Self {
        [0.0, 1.5, -2.0][s.below(3)]
    }
}
impl Sample for String {
    fn sample(s: &mut Source) -> Self {
        ["", "a", "web", "é"][s.below(4)].into()
    }
}
impl<const N: usize> Sample for [u8; N] {
    fn sample(s: &mut Source) -> Self {
        [[0; N], [7; N]][s.below(2)]
    }
}
impl<T: Sample> Sample for Option<T> {
    fn sample(s: &mut Source) -> Self {
        (s.below(2) == 1).then(|| T::sample(s))
    }
}
impl<T: Sample> Sample for Vec<T> {
    fn sample(s: &mut Source) -> Self {
        (0..s.below(3)).map(|_| T::sample(s)).collect()
    }
}
impl<K: Sample + Ord, V: Sample> Sample for BTreeMap<K, V> {
    fn sample(s: &mut Source) -> Self {
        (0..s.below(3))
            .map(|_| (K::sample(s), V::sample(s)))
            .collect()
    }
}
impl<T: Sample> Sample for Box<T> {
    fn sample(s: &mut Source) -> Self {
        Box::new(T::sample(s))
    }
}
impl<T: Sample> Sample for Arc<T> {
    fn sample(s: &mut Source) -> Self {
        Arc::new(T::sample(s))
    }
}

impl<T: Sample> Sample for crate::projections::Wrapper<T> {
    fn sample(s: &mut Source) -> Self {
        Self {
            metadata: Sample::sample(s),
            value: Sample::sample(s),
        }
    }
}
impl Sample for crate::wire::ProjectionNode {
    fn sample(s: &mut Source) -> Self {
        Self {
            key: Sample::sample(s),
            kind: crate::wire::ProjectionNodeKind::Leaf,
            leaf: Sample::sample(s),
            children: vec![],
        }
    }
}
impl Sample for crate::block::BlockSeal {
    fn sample(s: &mut Source) -> Self {
        Self {
            core: Sample::sample(s),
            reported: Sample::sample(s),
            signature: Sample::sample(s),
            write_seq: Sample::sample(s),
        }
    }
}
impl Sample for crate::block::Block {
    fn sample(s: &mut Source) -> Self {
        Self {
            block_seq: Sample::sample(s),
            epoch: Sample::sample(s),
            writes: vec![],
            time: Sample::sample(s),
            seal: Sample::sample(s),
        }
    }
}
impl Sample for crate::materialised::BlockMeta {
    fn sample(s: &mut Source) -> Self {
        Self {
            block_seq: Sample::sample(s),
            epoch: Sample::sample(s),
            time: Sample::sample(s),
            seal: Sample::sample(s),
        }
    }
}
