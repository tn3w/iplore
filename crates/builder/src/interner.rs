// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::borrow::Borrow;
use std::collections::HashMap;
use std::hash::Hash;

pub struct Interner<T> {
    pub list: Vec<T>,
    ids: HashMap<T, u32>,
}

impl<T> Default for Interner<T> {
    fn default() -> Self {
        Interner { list: Vec::new(), ids: HashMap::new() }
    }
}

impl<T: Clone + Eq + Hash> Interner<T> {
    pub fn id<Key>(&mut self, key: &Key) -> u32
    where
        T: Borrow<Key>,
        Key: ToOwned<Owned = T> + Eq + Hash + ?Sized,
    {
        if let Some(&id) = self.ids.get(key) {
            return id;
        }
        let id = self.list.len() as u32;
        self.list.push(key.to_owned());
        self.ids.insert(key.to_owned(), id);
        id
    }
}
