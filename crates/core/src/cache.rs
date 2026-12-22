//! Caché LRU genérica con tope estricto en bytes (§4).

use std::borrow::Borrow;
use std::collections::HashMap;
use std::fmt;
use std::hash::Hash;
use std::sync::Arc;

/// Valor con un peso aproximado en bytes.
pub trait Weighted {
    /// Peso en bytes; debe ser estable mientras el valor está en la caché.
    fn weight(&self) -> usize;
}

impl Weighted for Vec<u8> {
    fn weight(&self) -> usize {
        self.len()
    }
}

impl Weighted for Box<[u8]> {
    fn weight(&self) -> usize {
        self.len()
    }
}

impl Weighted for Arc<[u8]> {
    fn weight(&self) -> usize {
        self.len()
    }
}

impl Weighted for String {
    fn weight(&self) -> usize {
        self.len()
    }
}

/// Rechazo de un valor más pesado que la capacidad total de la caché.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TooLarge<V> {
    /// Valor devuelto al llamante.
    pub value: V,
    /// Peso del valor.
    pub weight: usize,
    /// Capacidad de la caché.
    pub capacity: usize,
}

impl<V> fmt::Display for TooLarge<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "el valor pesa {} bytes y la caché admite {}",
            self.weight, self.capacity
        )
    }
}

impl<V: fmt::Debug> std::error::Error for TooLarge<V> {}

struct Node<K, V> {
    key: K,
    value: V,
    weight: usize,
    prev: Option<usize>,
    next: Option<usize>,
}

/// Caché LRU cuyo peso total nunca supera `capacity_bytes`.
///
/// Implementada con `HashMap` + lista doblemente enlazada por índices; todas
/// las operaciones son O(1) amortizado (salvo las expulsiones encadenadas).
pub struct ByteLruCache<K, V> {
    map: HashMap<K, usize>,
    slots: Vec<Option<Node<K, V>>>,
    free: Vec<usize>,
    /// Más recientemente usado.
    head: Option<usize>,
    /// Menos recientemente usado.
    tail: Option<usize>,
    used: usize,
    capacity: usize,
}

impl<K: Hash + Eq + Clone, V: Weighted> ByteLruCache<K, V> {
    /// Caché vacía con tope de `capacity_bytes`.
    pub fn new(capacity_bytes: usize) -> Self {
        Self {
            map: HashMap::new(),
            slots: Vec::new(),
            free: Vec::new(),
            head: None,
            tail: None,
            used: 0,
            capacity: capacity_bytes,
        }
    }

    /// Bytes ocupados.
    pub fn used_bytes(&self) -> usize {
        self.used
    }

    /// Tope en bytes.
    pub fn capacity_bytes(&self) -> usize {
        self.capacity
    }

    /// Número de entradas.
    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// `true` si no hay entradas.
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// `true` si la clave está presente (no altera la recencia).
    pub fn contains<Q>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.map.contains_key(key)
    }

    /// Obtiene un valor y lo marca como el más reciente.
    pub fn get<Q>(&mut self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        let idx = *self.map.get(key)?;
        self.unlink(idx);
        self.push_front(idx);
        self.slots[idx].as_ref().map(|n| &n.value)
    }

    /// Obtiene un valor sin alterar la recencia.
    pub fn peek<Q>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        let idx = *self.map.get(key)?;
        self.slots[idx].as_ref().map(|n| &n.value)
    }

    /// Inserta (o reemplaza) un valor, expulsando los menos usados hasta que
    /// quepa. Rechaza valores más pesados que la capacidad total, sin
    /// modificar la caché.
    pub fn insert(&mut self, key: K, value: V) -> Result<(), TooLarge<V>> {
        let weight = value.weight();
        if weight > self.capacity {
            return Err(TooLarge {
                value,
                weight,
                capacity: self.capacity,
            });
        }
        self.remove(&key);
        while self.used + weight > self.capacity {
            if self.pop_lru().is_none() {
                break;
            }
        }
        let node = Node {
            key: key.clone(),
            value,
            weight,
            prev: None,
            next: None,
        };
        let idx = match self.free.pop() {
            Some(idx) => {
                self.slots[idx] = Some(node);
                idx
            }
            None => {
                self.slots.push(Some(node));
                self.slots.len() - 1
            }
        };
        self.push_front(idx);
        self.map.insert(key, idx);
        self.used += weight;
        Ok(())
    }

    /// Elimina una entrada y devuelve su valor.
    pub fn remove<Q>(&mut self, key: &Q) -> Option<V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        let idx = self.map.remove(key)?;
        Some(self.take_slot(idx).1)
    }

    /// Expulsa y devuelve la entrada menos usada recientemente.
    pub fn pop_lru(&mut self) -> Option<(K, V)> {
        let idx = self.tail?;
        let (key, value) = self.take_slot(idx);
        self.map.remove(&key);
        Some((key, value))
    }

    /// Vacía la caché.
    pub fn clear(&mut self) {
        self.map.clear();
        self.slots.clear();
        self.free.clear();
        self.head = None;
        self.tail = None;
        self.used = 0;
    }

    fn take_slot(&mut self, idx: usize) -> (K, V) {
        self.unlink(idx);
        let node = self.slots[idx].take().expect("índice vivo en el mapa");
        self.free.push(idx);
        self.used -= node.weight;
        (node.key, node.value)
    }

    fn unlink(&mut self, idx: usize) {
        let (prev, next) = {
            let n = self.slots[idx].as_ref().expect("nodo vivo");
            (n.prev, n.next)
        };
        match prev {
            Some(p) => self.node_mut(p).next = next,
            None => self.head = next,
        }
        match next {
            Some(n) => self.node_mut(n).prev = prev,
            None => self.tail = prev,
        }
        let n = self.node_mut(idx);
        n.prev = None;
        n.next = None;
    }

    fn push_front(&mut self, idx: usize) {
        let old_head = self.head;
        {
            let n = self.node_mut(idx);
            n.prev = None;
            n.next = old_head;
        }
        if let Some(h) = old_head {
            self.node_mut(h).prev = Some(idx);
        }
        self.head = Some(idx);
        if self.tail.is_none() {
            self.tail = Some(idx);
        }
    }

    fn node_mut(&mut self, idx: usize) -> &mut Node<K, V> {
        self.slots[idx].as_mut().expect("nodo vivo")
    }
}

impl<K, V> fmt::Debug for ByteLruCache<K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ByteLruCache")
            .field("len", &self.map.len())
            .field("used_bytes", &self.used)
            .field("capacity_bytes", &self.capacity)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug)]
    struct Blob(usize);
    impl Weighted for Blob {
        fn weight(&self) -> usize {
            self.0
        }
    }

    /// xorshift64* determinista para el test de propiedad (sin dependencias).
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
        }
        fn below(&mut self, n: u64) -> usize {
            usize::try_from(self.next() % n).unwrap()
        }
    }

    #[test]
    fn never_exceeds_capacity() {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        let mut cache: ByteLruCache<usize, Blob> = ByteLruCache::new(10_000);
        for _ in 0..20_000 {
            let key = rng.below(300);
            match rng.below(10) {
                0 => {
                    cache.remove(&key);
                }
                1..=2 => {
                    cache.get(&key);
                }
                _ => {
                    let w = rng.below(12_000);
                    let res = cache.insert(key, Blob(w));
                    assert_eq!(res.is_err(), w > 10_000);
                }
            }
            assert!(cache.used_bytes() <= cache.capacity_bytes());
            let sum: usize = cache
                .map
                .values()
                .map(|&i| cache.slots[i].as_ref().unwrap().weight)
                .sum();
            assert_eq!(sum, cache.used_bytes());
        }
    }

    #[test]
    fn evicts_least_recently_used() {
        let mut cache = ByteLruCache::new(30);
        cache.insert("a", Blob(10)).unwrap();
        cache.insert("b", Blob(10)).unwrap();
        cache.insert("c", Blob(10)).unwrap();
        assert!(cache.get("a").is_some()); // "b" pasa a ser el LRU
        cache.insert("d", Blob(10)).unwrap();
        assert!(cache.contains("a") && cache.contains("c") && cache.contains("d"));
        assert!(!cache.contains("b"));
        // Un ítem grande expulsa varios, empezando por el LRU ("c").
        cache.insert("e", Blob(25)).unwrap();
        assert!(cache.contains("e"));
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.used_bytes(), 25);
    }

    #[test]
    fn rejects_items_heavier_than_capacity() {
        let mut cache = ByteLruCache::new(8);
        cache.insert(1, vec![0u8; 4]).unwrap();
        let err = cache.insert(2, vec![0u8; 9]).unwrap_err();
        assert_eq!((err.weight, err.capacity, err.value.len()), (9, 8, 9));
        assert!(cache.contains(&1), "el rechazo no modifica la caché");
        assert_eq!(cache.used_bytes(), 4);
    }

    #[test]
    fn replace_updates_weight() {
        let mut cache = ByteLruCache::new(100);
        cache.insert("k", String::from("hola")).unwrap();
        cache.insert("k", String::from("hola mundo")).unwrap();
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.used_bytes(), 10);
        assert_eq!(cache.peek("k").map(String::as_str), Some("hola mundo"));
        assert_eq!(cache.remove("k").as_deref(), Some("hola mundo"));
        assert_eq!(cache.used_bytes(), 0);
        assert!(cache.pop_lru().is_none());
    }
}
