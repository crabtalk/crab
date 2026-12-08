-- The sites the owner measures. A removed site keeps its history and takes no new hits; `zone` is its Cloudflare zone, once found.
CREATE TABLE sites (
    domain TEXT PRIMARY KEY,
    added_at INTEGER NOT NULL,
    removed_at INTEGER,
    zone TEXT
);

-- Each page view and named event a site's snippet or the owner's backend recorded, with the channel it came from.
CREATE TABLE hits (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    domain TEXT NOT NULL,
    visitor TEXT NOT NULL,
    session TEXT NOT NULL,
    kind TEXT NOT NULL,
    path TEXT,
    channel TEXT NOT NULL,
    referrer TEXT,
    source TEXT,
    medium TEXT,
    campaign TEXT,
    name TEXT,
    at INTEGER NOT NULL
);
CREATE INDEX hits_visitor ON hits (visitor, at);
CREATE INDEX hits_at ON hits (at);
CREATE INDEX hits_domain ON hits (domain, at);
CREATE INDEX hits_view_session ON hits (visitor, domain, session, at) WHERE kind = 'view';

-- Stripe payments, each tied to a visitor by its checkout metadata or its customer.
CREATE TABLE payments (
    id TEXT PRIMARY KEY,
    customer TEXT,
    visitor TEXT,
    session TEXT,
    amount INTEGER NOT NULL,
    currency TEXT NOT NULL,
    at INTEGER NOT NULL
);
CREATE INDEX payments_customer ON payments (customer);
CREATE INDEX payments_at ON payments (at);

CREATE TABLE customers (
    id TEXT PRIMARY KEY,
    visitor TEXT NOT NULL
);

-- How far each Stripe list has been read, in Unix seconds.
CREATE TABLE cursors (
    kind TEXT PRIMARY KEY,
    created INTEGER NOT NULL
);

CREATE VIEW analytics_sales AS
SELECT p.id, p.customer, COALESCE(p.visitor, c.visitor) AS visitor,
       p.session, p.amount, p.currency, p.at,
       CASE
         WHEN p.customer IS NOT NULL THEN 'c:' || p.customer
         WHEN p.visitor IS NOT NULL THEN 'v:' || p.visitor
         ELSE 'p:' || p.id
       END AS payer
FROM payments p LEFT JOIN customers c ON c.id = p.customer;
