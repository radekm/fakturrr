-- Výchozí schéma databáze Fakturrr!
-- Desetinná čísla (množství, ceny, sazby DPH) se ukládají jako text.
-- Data se ukládají jako text ve tvaru RRRR-MM-DD.

-- Údaje dodavatele (uživatele). Vždy nejvýše jeden řádek s id = 1.
CREATE TABLE supplier (
    id              INTEGER PRIMARY KEY CHECK (id = 1),
    name            TEXT NOT NULL,
    street          TEXT NOT NULL,
    city            TEXT NOT NULL,
    postal_code     TEXT NOT NULL,
    ico             TEXT NOT NULL,
    dic             TEXT,
    vat_payer       INTEGER NOT NULL CHECK (vat_payer IN (0, 1)),
    bank_account    TEXT NOT NULL,
    registry_note   TEXT NOT NULL
);

-- Odběratelé.
CREATE TABLE customers (
    id              INTEGER PRIMARY KEY,
    name            TEXT NOT NULL,
    street          TEXT NOT NULL,
    city            TEXT NOT NULL,
    postal_code     TEXT NOT NULL,
    ico             TEXT NOT NULL,
    dic             TEXT
);

-- Faktury. Údaje dodavatele a odběratele jsou snímkem z okamžiku vystavení,
-- pozdější změny v tabulkách supplier a customers se na fakturu nepromítnou.
CREATE TABLE invoices (
    id                      INTEGER PRIMARY KEY,
    year                    INTEGER NOT NULL,
    seq                     INTEGER NOT NULL CHECK (seq > 0),
    -- Odkaz jen pro pohodlí UI. Fakturu popisuje snímek níže.
    customer_id             INTEGER REFERENCES customers (id) ON DELETE SET NULL,
    issue_date              TEXT NOT NULL,
    taxable_date            TEXT,
    due_date                TEXT NOT NULL,
    currency                TEXT NOT NULL,

    supplier_name           TEXT NOT NULL,
    supplier_street         TEXT NOT NULL,
    supplier_city           TEXT NOT NULL,
    supplier_postal_code    TEXT NOT NULL,
    supplier_ico            TEXT NOT NULL,
    supplier_dic            TEXT,
    supplier_vat_payer      INTEGER NOT NULL CHECK (supplier_vat_payer IN (0, 1)),
    supplier_bank_account   TEXT NOT NULL,
    supplier_registry_note  TEXT NOT NULL,

    customer_name           TEXT NOT NULL,
    customer_street         TEXT NOT NULL,
    customer_city           TEXT NOT NULL,
    customer_postal_code    TEXT NOT NULL,
    customer_ico            TEXT NOT NULL,
    customer_dic            TEXT,

    created_at              TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at              TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),

    UNIQUE (year, seq)
);

-- Položky faktury.
CREATE TABLE invoice_items (
    id              INTEGER PRIMARY KEY,
    invoice_id      INTEGER NOT NULL REFERENCES invoices (id) ON DELETE CASCADE,
    position        INTEGER NOT NULL,
    quantity        TEXT NOT NULL,
    unit            TEXT NOT NULL,
    description     TEXT NOT NULL,
    unit_price      TEXT NOT NULL,
    -- U neplátce DPH NULL.
    vat_rate        TEXT,

    UNIQUE (invoice_id, position)
);
