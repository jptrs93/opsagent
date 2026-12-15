/// The size of a sealed file in bytes, as the node that holds it states it.
/// One tebibyte is far above what a node seals into one file.
scalar ChunkBytes@S1 = u64 {
    laws value {
        at_most_one_tebibyte@1 {
            assert self <= 1099511627776
        }
    }
}

/// The rows of a sealed file, as the node that holds it states them.
scalar ChunkRows@S2 = u64 {
    laws value {
        at_most_two_to_the_40@1 {
            assert self <= 1099511627776
        }
    }
}
