-- Číselné řady faktur.
--
-- Faktury se místo podle roku číslují v číselných řadách. Tabulky faktur
-- se vytvoří znovu s odkazem na řadu místo sloupce year. Zatím do nich nic
-- nezapisuje, takže je jde smazat bez převodu dat.

-- Řada patří k jednomu roku. Další číslo se neukládá, počítá se
-- z nejvyššího použitého pořadí a hodnoty start_from.
CREATE TABLE number_series (
    id              INTEGER PRIMARY KEY,
    year            INTEGER NOT NULL UNIQUE CHECK (year BETWEEN 2000 AND 2099),
    start_from      INTEGER NOT NULL DEFAULT 1 CHECK (start_from >= 1)
);

DROP TABLE invoice_items;
DROP TABLE invoices;

-- Faktury. Údaje dodavatele a odběratele jsou snímkem z okamžiku vystavení,
-- pozdější změny v tabulkách supplier a customers se na fakturu nepromítnou.
CREATE TABLE invoices (
    id                      INTEGER PRIMARY KEY,
    -- Řadu s fakturami nejde smazat.
    series_id               INTEGER NOT NULL REFERENCES number_series (id) ON DELETE RESTRICT,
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

    UNIQUE (series_id, seq)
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
