use crate::page::Slot;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FreePages {
    used: Vec<u64>,
    lowest: usize,
    pub page_count: u32,
    pub free_count: u32,
}

impl FreePages {
    pub(crate) fn new(page_count: u32) -> Self {
        let mut pages = Self {
            used: vec![0; page_count.div_ceil(64) as usize],
            lowest: 0,
            page_count,
            free_count: page_count,
        };
        pages.claim(Slot::A.page());
        pages.claim(Slot::B.page());
        pages
    }

    pub(crate) fn claim(&mut self, page: u32) {
        assert!(
            page < self.page_count && self.is_free(page),
            "page {} of {} is not free",
            page,
            self.page_count
        );
        self.used[(page / 64) as usize] |= 1 << (page % 64);
        self.free_count -= 1;
        while self.used.get(self.lowest) == Some(&u64::MAX) {
            self.lowest += 1;
        }
    }

    pub fn take(&mut self, pages: usize) -> Vec<u32> {
        assert!(pages as u32 <= self.free_count, "a take of free pages");
        let mut taken = Vec::with_capacity(pages);
        while taken.len() < pages {
            let free = !self.used[self.lowest];
            let page = self.lowest as u32 * 64 + free.trailing_zeros();
            self.claim(page);
            taken.push(page);
        }
        taken
    }

    // Prefer a single extent. If fragmented, fill the lowest holes before growing.
    pub fn take_run(&mut self, count: usize) -> Vec<u32> {
        if count < 2 {
            return self.take(count);
        }
        let mut start = (self.lowest * 64) as u32;
        let mut run = 0;
        for (i, &word) in self.used.iter().enumerate().skip(self.lowest) {
            let base = i as u32 * 64;
            if word == u64::MAX {
                start = base + 64;
                run = 0;
                continue;
            }
            for bit in 0..64.min(self.page_count - base) {
                if word & (1 << bit) != 0 {
                    run = 0;
                    start = base + bit + 1;
                } else {
                    run += 1;
                    if run == count {
                        let pages: Vec<_> = (start..=base + bit).collect();
                        for &page in &pages {
                            self.claim(page);
                        }
                        return pages;
                    }
                }
            }
        }
        self.take(count)
    }

    pub fn free(&mut self, pages: &[u32]) {
        for &page in pages {
            assert!(!self.is_free(page), "page {} is free already", page);
            self.used[(page / 64) as usize] &= !(1 << (page % 64));
            self.free_count += 1;
            self.lowest = self.lowest.min((page / 64) as usize);
        }
    }

    pub fn grow(&mut self, added_pages: u32) {
        self.page_count += added_pages;
        self.free_count += added_pages;
        self.used.resize(self.page_count.div_ceil(64) as usize, 0);
    }

    pub(crate) fn is_free(&self, page: u32) -> bool {
        self.used[(page / 64) as usize] & (1 << (page % 64)) == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_after_the_root_slots_is_free_at_first() {
        let mut free = FreePages::new(6);
        assert_eq!(free.free_count, 4);
        assert_eq!(free.take(4), [2, 3, 4, 5]);
        assert_eq!(free.free_count, 0);
    }

    #[test]
    fn a_take_gives_the_lowest_free_pages() {
        let mut free = FreePages::new(200);
        free.claim(3);
        free.claim(64);
        assert_eq!(free.take(3), [2, 4, 5]);
        assert_eq!(free.take(60).last(), Some(&66));
        assert_eq!(free.free_count, 200 - 2 - 2 - 63);
    }

    #[test]
    fn a_freed_page_is_taken_again() {
        let mut free = FreePages::new(10);
        free.take(8);
        free.free(&[4, 8]);
        assert_eq!(free.free_count, 2);
        assert_eq!(free.take(2), [4, 8]);
    }

    #[test]
    fn a_page_freed_below_the_last_take_is_the_next_taken() {
        let mut free = FreePages::new(300);
        assert_eq!(free.take(200).last(), Some(&201));
        free.free(&[70, 5]);
        assert_eq!(free.take(3), [5, 70, 202]);
        free.free(&[130]);
        assert_eq!(free.take(2), [130, 203]);
    }

    #[test]
    fn a_take_after_a_load_skips_the_pages_claimed() {
        let mut free = FreePages::new(200);
        (2..130).for_each(|page| free.claim(page));
        assert_eq!(free.take(2), [130, 131]);
    }

    #[test]
    fn a_file_with_no_free_page_grows_and_gives_the_pages_added() {
        let mut free = FreePages::new(128);
        free.take(126);
        assert_eq!(free.free_count, 0);
        free.grow(70);
        assert_eq!(free.take(2), [128, 129]);
        assert_eq!(free.free_count, 68);
    }

    #[test]
    fn the_pages_a_file_grows_by_are_free() {
        let mut free = FreePages::new(4);
        free.take(2);
        free.grow(100);
        assert_eq!(free.free_count, 100);
        assert_eq!(free.take(2), [4, 5]);
    }
}
