CREATE TABLE memory (
    tenant TEXT NOT NULL,
    subject TEXT NOT NULL,
    key TEXT NOT NULL,
    value TEXT NOT NULL CHECK (json_valid(value)),
    PRIMARY KEY (tenant, subject, key)
);
PRAGMA user_version = 4;
