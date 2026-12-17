PRAGMA user_version = 1;
CREATE TABLE blocks (
    seq INTEGER PRIMARY KEY,
    source_block INTEGER UNIQUE,
    epoch INTEGER NOT NULL,
    time INTEGER NOT NULL,
    core_seq INTEGER NOT NULL,
    core_hash BLOB NOT NULL,
    reported_seq INTEGER NOT NULL,
    reported_hash BLOB NOT NULL,
    core_root BLOB NOT NULL,
    reported_root BLOB NOT NULL
);
CREATE TABLE events (
    stream INTEGER NOT NULL,
    write_seq INTEGER NOT NULL,
    block_seq INTEGER NOT NULL REFERENCES blocks(seq) DEFERRABLE INITIALLY DEFERRED,
    header BLOB NOT NULL,
    signature BLOB,
    PRIMARY KEY (stream, write_seq)
) WITHOUT ROWID;
CREATE INDEX events_by_block ON events(block_seq, stream, write_seq);
CREATE TABLE mutations (
    stream INTEGER NOT NULL,
    write_seq INTEGER NOT NULL,
    idx INTEGER NOT NULL,
    entity_type INTEGER NOT NULL,
    entity_id INTEGER NOT NULL,
    version INTEGER NOT NULL,
    kind INTEGER NOT NULL,
    source_id INTEGER NOT NULL,
    payload BLOB,
    PRIMARY KEY (stream, write_seq, idx),
    UNIQUE (entity_type, entity_id, version),
    FOREIGN KEY (stream, write_seq) REFERENCES events(stream, write_seq),
    CHECK ((kind = 3) = (payload IS NULL))
) WITHOUT ROWID;
CREATE TABLE series (
    entity_type INTEGER PRIMARY KEY,
    next_id INTEGER NOT NULL,
    group_hash BLOB NOT NULL
);
