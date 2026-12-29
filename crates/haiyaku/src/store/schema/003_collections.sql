-- A physical EPUB and its spine are shared by all of its completed stories.
CREATE TABLE main.haiyaku_collection (
    file          TEXT NOT NULL PRIMARY KEY CHECK (
        typeof(file) = 'text'
        AND length(file) = 64
        AND instr(file, char(0)) = 0
        AND file NOT GLOB '*[^0-9a-f]*'
    ),
    block_version INTEGER NOT NULL CHECK (block_version > 0)
);

CREATE TABLE main.haiyaku_collection_document (
    file    TEXT NOT NULL REFERENCES haiyaku_collection (file),
    ordinal INTEGER NOT NULL CHECK (ordinal >= 0),
    path    TEXT NOT NULL,
    blocks  INTEGER NOT NULL CHECK (blocks >= 0),
    PRIMARY KEY (file, ordinal),
    UNIQUE (file, path)
);

CREATE TABLE main.haiyaku_story (
    file         TEXT NOT NULL REFERENCES haiyaku_collection (file),
    id           TEXT NOT NULL CHECK (id <> ''),
    book         TEXT NOT NULL UNIQUE REFERENCES haiyaku_book (sha256),
    -- The exclusive end may be the one-past-spine sentinel rather than a block.
    end_document INTEGER NOT NULL CHECK (end_document >= 0),
    end_block    INTEGER NOT NULL CHECK (end_block >= 0),
    PRIMARY KEY (file, id)
);

CREATE TABLE main.haiyaku_story_chapter (
    book     TEXT NOT NULL REFERENCES haiyaku_story (book),
    number   INTEGER NOT NULL CHECK (number > 0),
    document INTEGER NOT NULL CHECK (document >= 0),
    block    INTEGER NOT NULL CHECK (block >= 0),
    -- Layout is immutable even when a log's chapter rows are replaced.
    PRIMARY KEY (book, number)
);
