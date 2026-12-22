//! A small "shop" sample database (the same schema the design mockups use), so a
//! fresh install has something to explore. Data is deterministic (no RNG crate).

use std::path::Path;

use rusqlite::{Connection, params};

const SCHEMA: &str = "
CREATE TABLE customers (
  id          INTEGER PRIMARY KEY,
  email       TEXT NOT NULL UNIQUE,
  name        TEXT NOT NULL,
  country     TEXT NOT NULL,
  created_at  TEXT NOT NULL
);
CREATE TABLE categories (id INTEGER PRIMARY KEY, name TEXT NOT NULL, parent_id INTEGER REFERENCES categories(id));
CREATE TABLE products (
  id          INTEGER PRIMARY KEY,
  sku         TEXT NOT NULL UNIQUE,
  name        TEXT NOT NULL,
  category_id INTEGER NOT NULL REFERENCES categories(id),
  price       NUMERIC NOT NULL
);
CREATE TABLE orders (
  id          INTEGER PRIMARY KEY,
  customer_id INTEGER NOT NULL REFERENCES customers(id),
  status      TEXT NOT NULL DEFAULT 'pending'
              CHECK (status IN ('pending','processing','shipped','delivered','cancelled','refunded')),
  total       NUMERIC NOT NULL DEFAULT 0,
  currency    TEXT NOT NULL DEFAULT 'USD',
  created_at  TEXT NOT NULL,
  shipped_at  TEXT,
  note        TEXT
);
CREATE TABLE order_items (
  id         INTEGER PRIMARY KEY,
  order_id   INTEGER NOT NULL REFERENCES orders(id),
  product_id INTEGER NOT NULL REFERENCES products(id),
  qty        INTEGER NOT NULL,
  price      NUMERIC NOT NULL
);
CREATE INDEX orders_customer_idx ON orders(customer_id);
CREATE INDEX orders_created_idx ON orders(created_at);
CREATE INDEX order_items_order_idx ON order_items(order_id);
CREATE VIEW v_daily_revenue AS
  SELECT date(created_at) AS day, count(*) AS orders, round(sum(total), 2) AS revenue
  FROM orders WHERE status <> 'cancelled' GROUP BY 1 ORDER BY 1 DESC;
CREATE VIEW v_top_customers AS
  SELECT c.id, c.email, count(o.id) AS orders, round(sum(o.total), 2) AS revenue
  FROM customers c JOIN orders o ON o.customer_id = c.id
  GROUP BY c.id ORDER BY revenue DESC;
";

const FIRST: &[&str] = &["ada", "linus", "grace", "ken", "barbara", "dennis", "margaret", "guido", "anders", "frances"];
const LAST: &[&str] = &["lovelace", "torvalds", "hopper", "thompson", "liskov", "ritchie", "hamilton", "rossum", "hejlsberg", "allen"];
const COUNTRIES: &[&str] = &["US", "DE", "GB", "IN", "CA", "FR", "JP", "BR"];
const CATEGORIES: &[&str] = &["Keyboards", "Mice", "Monitors", "Cables", "Desks", "Chairs", "Audio", "Storage"];
const STATUSES: &[&str] = &["shipped", "shipped", "delivered", "processing", "pending", "shipped", "cancelled", "refunded"];
const CURRENCIES: &[&str] = &["USD", "USD", "EUR", "GBP", "CAD"];
const NOTES: &[&str] = &["Gift wrap", "Leave at front desk", "Customer request", "Split shipment", "Priority", "Damaged in transit"];

/// Tiny deterministic PRNG (xorshift) so the demo is reproducible.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn ts(day: usize, secs: usize) -> String {
    // November 2026, `day` 0-based
    let (h, m, s) = (secs / 3600 % 24, secs / 60 % 60, secs % 60);
    let month_day = day % 30 + 1;
    format!("2026-11-{month_day:02} {h:02}:{m:02}:{s:02}")
}

/// Create the demo database at `path` (overwriting nothing: fails if tables exist).
pub fn create(path: &Path) -> rusqlite::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).ok();
    }
    let mut conn = Connection::open(path)?;
    let tx = conn.transaction()?;
    tx.execute_batch(SCHEMA)?;
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for i in 0..400usize {
        let (f, l) = (FIRST[i % FIRST.len()], LAST[(i / FIRST.len()) % LAST.len()]);
        tx.execute(
            "INSERT INTO customers (email, name, country, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![
                format!("{f}.{l}{i}@example.com"),
                format!("{}{} {}{}", &f[..1].to_uppercase(), &f[1..], &l[..1].to_uppercase(), &l[1..]),
                COUNTRIES[rng.below(COUNTRIES.len())],
                ts(rng.below(30), rng.below(86_400)),
            ],
        )?;
    }
    for c in CATEGORIES {
        tx.execute("INSERT INTO categories (name) VALUES (?1)", params![c])?;
    }
    for i in 0..120usize {
        let cat = i % CATEGORIES.len();
        tx.execute(
            "INSERT INTO products (sku, name, category_id, price) VALUES (?1, ?2, ?3, ?4)",
            params![
                format!("SKU-{:05}", 10_000 + i * 7),
                format!("{} model {}", CATEGORIES[cat].trim_end_matches('s'), i + 1),
                cat as i64 + 1,
                (rng.below(50_000) as f64 / 100.0 + 5.0),
            ],
        )?;
    }
    for i in 0..5_000usize {
        let status = STATUSES[rng.below(STATUSES.len())];
        let day = i * 30 / 5_000;
        let created = ts(day, rng.below(86_400));
        let shipped = matches!(status, "shipped" | "delivered" | "refunded").then(|| ts(day + 1 + rng.below(3), rng.below(86_400)));
        let note = (rng.below(5) == 0).then(|| NOTES[rng.below(NOTES.len())]);
        tx.execute(
            "INSERT INTO orders (id, customer_id, status, total, currency, created_at, shipped_at, note)
             VALUES (?1, ?2, ?3, 0, ?4, ?5, ?6, ?7)",
            params![10_421 + i as i64, rng.below(400) as i64 + 1, status, CURRENCIES[rng.below(CURRENCIES.len())], created, shipped, note],
        )?;
        for _ in 0..1 + rng.below(4) {
            let product = rng.below(120) as i64 + 1;
            tx.execute(
                "INSERT INTO order_items (order_id, product_id, qty, price)
                 SELECT ?1, id, ?2, price FROM products WHERE id = ?3",
                params![10_421 + i as i64, 1 + rng.below(3) as i64, product],
            )?;
        }
    }
    tx.execute_batch(
        "UPDATE orders SET total = (SELECT round(coalesce(sum(qty * price), 0), 2) FROM order_items WHERE order_id = orders.id);
         UPDATE orders SET total = 0 WHERE status = 'cancelled';",
    )?;
    tx.commit()
}

#[cfg(test)]
mod tests {
    #[test]
    fn creates_demo_db() {
        let path = std::env::temp_dir().join(format!("rbeaver-demo-{}.db", std::process::id()));
        std::fs::remove_file(&path).ok();
        super::create(&path).unwrap();
        let conn = rusqlite::Connection::open(&path).unwrap();
        let n: i64 = conn.query_row("SELECT count(*) FROM orders WHERE total > 0", [], |r| r.get(0)).unwrap();
        assert!(n > 3_000, "{n}");
        std::fs::remove_file(&path).ok();
    }
}
