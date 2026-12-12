// Each node lists older subtrees followed by its newest leaves. Decide
// merges before assigning slots so a removed node is never written.
use crate::buffer::{Kind, PageCache, PagePool, WriteBuffer, writable};
use crate::pages::chunk_index::{self, ChunkIndexPage};
use crate::pages::series_root::{INDEX_PAGES, ROOT_PAGES, SeriesRootPage};
use std::collections::BTreeMap;

pub(crate) fn merge_limit(capacity: usize) -> usize {
    capacity * 3 / 4
}

pub(crate) struct Editor<'a> {
    pub cache: &'a PageCache,
    pub pool: &'a mut PagePool,
    pub buffer: &'a mut WriteBuffer,
    pub retired: &'a mut Vec<u32>,
    pub changes: &'a BTreeMap<u32, Vec<u32>>,
}

#[derive(Default)]
struct Branch {
    old: Option<u32>,
    indexes: Vec<u32>,
    roots: Vec<u32>,
}

impl Branch {
    fn len(&self) -> usize {
        self.indexes.len() + self.roots.len()
    }
}

impl Editor<'_> {
    pub(crate) fn update(&mut self, head: &mut SeriesRootPage<&mut [u8]>, added: &[u32]) {
        let mut branches = self.subtrees(head.index_pages().iter());
        let mut roots = self.leaves(head.root_pages().iter());
        roots.extend_from_slice(added);
        let capacity = chunk_index::capacity(self.pool.size);
        if roots.len() > ROOT_PAGES {
            // Move the oldest groups of direct references into the newest
            // branch, using its spare capacity before allocating another.
            let spill = roots.len() / ROOT_PAGES * ROOT_PAGES;
            if branches.is_empty() {
                branches.push(Branch::default());
            }
            branches
                .last_mut()
                .unwrap()
                .roots
                .extend(roots.drain(..spill));
        }
        let mut indexes = self.finish(branches, &mut roots, true);
        while indexes.len() > INDEX_PAGES {
            let group = indexes.len().min(capacity);
            let parent = self.node(&indexes[..group], &[], None);
            indexes.splice(..group, [parent]);
        }
        head.set_index_pages(&indexes);
        head.set_root_pages(&roots);
    }

    fn leaves(&self, old: impl Iterator<Item = u32>) -> Vec<u32> {
        let mut numbers = Vec::new();
        for page in old {
            match self.changes.get(&page) {
                Some(new) => numbers.extend_from_slice(new),
                None => numbers.push(page),
            }
        }
        numbers
    }

    fn subtrees(&mut self, old: impl Iterator<Item = u32>) -> Vec<Branch> {
        let mut out: Vec<Branch> = Vec::new();
        let limit = merge_limit(chunk_index::capacity(self.pool.size));
        for page in old {
            let index = ChunkIndexPage {
                bytes: &self.cache.pages[&page],
            };
            let children = self.subtrees(index.index_pages().iter());
            let mut roots = self.leaves(index.root_pages().iter());
            let indexes = self.finish(children, &mut roots, false);
            if indexes.is_empty() && roots.is_empty() {
                self.retired.push(page);
            } else if let Some(left) = out.last_mut()
                && (left.roots.is_empty() || indexes.is_empty())
                && left.len() + indexes.len() + roots.len() <= limit
            {
                // The merged node must still have all subtrees before leaves.
                left.indexes.extend(indexes);
                left.roots.extend(roots);
                self.retired.push(page);
            } else {
                out.push(Branch {
                    old: Some(page),
                    indexes,
                    roots,
                });
            }
        }
        out
    }

    // A trailing child can give its references directly to its parent
    // without interleaving newer subtrees and older leaves.
    fn finish(&mut self, mut children: Vec<Branch>, roots: &mut Vec<u32>, head: bool) -> Vec<u32> {
        let mut promoted = Vec::new();
        let capacity = chunk_index::capacity(self.pool.size);
        while let Some(last) = children.last() {
            let indexes = children.len() - 1 + last.indexes.len();
            let leaves = roots.len() + last.roots.len();
            let fits = if head {
                indexes <= INDEX_PAGES && leaves <= ROOT_PAGES
            } else {
                indexes + leaves <= capacity
            };
            if !fits {
                break;
            }
            let child = children.pop().unwrap();
            self.retired.extend(child.old);
            roots.splice(..0, child.roots);
            if !child.indexes.is_empty() {
                promoted = child.indexes;
                break;
            }
        }
        let mut indexes = self.publish(children);
        indexes.extend(promoted);
        indexes
    }

    fn publish(&mut self, branches: Vec<Branch>) -> Vec<u32> {
        let cap = chunk_index::capacity(self.pool.size);
        let mut out = Vec::new();
        for branch in branches {
            let Branch {
                old,
                indexes,
                roots,
            } = branch;
            if let Some(page) = old {
                let view = ChunkIndexPage {
                    bytes: &self.cache.pages[&page],
                };
                if view.index_pages().iter().eq(indexes.iter().copied())
                    && view.root_pages().iter().eq(roots.iter().copied())
                {
                    out.push(page);
                    continue;
                }
            }
            let take = indexes.len().min(cap);
            let end = roots.len().min(cap - take);
            out.push(self.node(&indexes[..take], &roots[..end], old));
            for part in indexes[take..].chunks(cap) {
                out.push(self.node(part, &[], None));
            }
            for part in roots[end..].chunks(cap) {
                out.push(self.node(&[], part, None));
            }
        }
        out
    }

    fn node(&mut self, indexes: &[u32], leaves: &[u32], replaces: Option<u32>) -> u32 {
        let mut bytes = self.pool.take(None);
        ChunkIndexPage {
            bytes: writable(&mut bytes),
        }
        .write(indexes, leaves);
        self.buffer.push(Kind::Index, bytes, replaces)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::PAGE;

    fn index(cache: &mut PageCache, id: u32, children: &[u32], roots: std::ops::Range<u32>) {
        let mut page = ChunkIndexPage {
            bytes: vec![0; PAGE],
        };
        page.write(children, &roots.collect::<Vec<_>>());
        cache.pages.insert(id, page.bytes.into());
    }

    #[test]
    fn siblings_merge_at_three_quarters_of_the_reference_capacity() {
        let mut cache = PageCache::default();
        index(&mut cache, 2, &[], 100..500);
        index(&mut cache, 3, &[], 500..900);
        for first in [134, 135] {
            let mut bytes = vec![0; PAGE];
            let mut head = SeriesRootPage::on(&mut bytes[..]);
            head.set_index_pages(&[2, 3]);
            let mut buffer = WriteBuffer::default();
            let mut retired = Vec::new();
            let changes = (100..first).map(|n| (n, Vec::new())).collect();
            Editor {
                cache: &cache,
                pool: &mut PagePool {
                    size: PAGE,
                    spare: vec![],
                    run: vec![],
                },
                buffer: &mut buffer,
                retired: &mut retired,
                changes: &changes,
            }
            .update(&mut head, &[]);
            assert_eq!(buffer.slots.len(), 1);
            let slot = buffer.slots[0].as_ref().unwrap();
            assert_eq!(slot.replaces, Some(2));
            let node = ChunkIndexPage {
                bytes: &slot.bytes[..],
            };
            if first == 134 {
                assert_eq!(head.index_pages().len(), 2);
                assert!(retired.is_empty());
                assert!(node.root_pages().iter().eq(first..500));
            } else {
                assert_eq!(head.index_pages().len(), 1);
                assert_eq!(retired, [3]);
                assert!(node.root_pages().iter().eq(first..900));
            }
        }
    }

    #[test]
    fn collapse_a_level_and_promote_the_newest_leaves_in_order() {
        let mut cache = PageCache::default();
        index(&mut cache, 2, &[3, 4], 1130..1140);
        index(&mut cache, 3, &[], 100..1100);
        index(&mut cache, 4, &[], 1100..1130);
        let mut bytes = vec![0; PAGE];
        let mut head = SeriesRootPage::on(&mut bytes[..]);
        head.set_index_pages(&[2]);
        head.set_root_pages(&[1140]);
        let mut buffer = WriteBuffer::default();
        let mut retired = Vec::new();
        Editor {
            cache: &cache,
            pool: &mut PagePool {
                size: PAGE,
                spare: vec![],
                run: vec![],
            },
            buffer: &mut buffer,
            retired: &mut retired,
            changes: &BTreeMap::new(),
        }
        .update(&mut head, &[1141]);
        assert!(buffer.slots.is_empty());
        assert_eq!(retired, [4, 2]);
        assert!(head.index_pages().iter().eq([3]));
        assert!(head.root_pages().iter().eq(1100..1142));
    }
}
