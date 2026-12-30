-- The provisional roster is independent of the completed chapter's log.
CREATE TABLE main.haiyaku_provisional (
    book       TEXT NOT NULL PRIMARY KEY REFERENCES haiyaku_story (book) ON DELETE CASCADE,
    format     INTEGER NOT NULL CHECK (format = 1),
    group_size INTEGER NOT NULL CHECK (group_size = 10)
);

CREATE TABLE main.haiyaku_provisional_group (
    book        TEXT NOT NULL REFERENCES haiyaku_provisional (book) ON DELETE CASCADE,
    number      INTEGER NOT NULL CHECK (number > 0),
    event_count INTEGER NOT NULL CHECK (event_count >= 0),
    PRIMARY KEY (book, number)
);

CREATE TABLE main.haiyaku_provisional_event (
    book              TEXT NOT NULL,
    number            INTEGER NOT NULL,
    seq               INTEGER NOT NULL CHECK (seq > 0),
    document          INTEGER NOT NULL CHECK (document >= 0),
    block             INTEGER NOT NULL CHECK (block >= 0),
    quote             TEXT NOT NULL,
    type              TEXT NOT NULL,
    name_entity       TEXT,
    text              TEXT,
    given             TEXT,
    surname           TEXT,
    title             TEXT,
    title_sex         TEXT CHECK (title_sex IN ('male', 'female')),
    appearance_entity TEXT,
    from_entity       TEXT,
    to_entity         TEXT,
    kind              TEXT CHECK (kind IN (
        'family', 'romance', 'friend', 'ally', 'rival', 'enemy',
        'mentor', 'serves', 'colleague', 'acquaintance', 'owns'
    )),
    note              TEXT,
    same_as_entity    TEXT,
    other             TEXT,
    overturn_from     TEXT,
    overturn_to       TEXT,
    overturn_kind     TEXT CHECK (overturn_kind IN (
        'family', 'romance', 'friend', 'ally', 'rival', 'enemy',
        'mentor', 'serves', 'colleague', 'acquaintance', 'owns'
    )),
    overturn_note     TEXT,
    PRIMARY KEY (book, seq),
    FOREIGN KEY (book, number) REFERENCES haiyaku_provisional_group (book, number) ON DELETE CASCADE,
    CHECK (type IN ('introduced', 'named', 'alias', 'appeared', 'relation', 'same_as', 'overturned')),
    CHECK (CASE WHEN type IN ('introduced', 'named', 'alias')
           THEN name_entity IS NOT NULL AND text IS NOT NULL
           ELSE name_entity IS NULL AND text IS NULL AND given IS NULL
                AND surname IS NULL AND title IS NULL AND title_sex IS NULL END),
    CHECK ((type = 'appeared') = (appearance_entity IS NOT NULL)),
    CHECK (CASE WHEN type = 'relation'
           THEN from_entity IS NOT NULL AND to_entity IS NOT NULL AND kind IS NOT NULL AND note IS NOT NULL
           ELSE from_entity IS NULL AND to_entity IS NULL AND kind IS NULL AND note IS NULL END),
    CHECK (CASE WHEN type = 'same_as'
           THEN same_as_entity IS NOT NULL AND other IS NOT NULL
           ELSE same_as_entity IS NULL AND other IS NULL END),
    CHECK (CASE WHEN type = 'overturned'
           THEN overturn_from IS NOT NULL AND overturn_to IS NOT NULL
                AND overturn_kind IS NOT NULL AND overturn_note IS NOT NULL
           ELSE overturn_from IS NULL AND overturn_to IS NULL
                AND overturn_kind IS NULL AND overturn_note IS NULL END)
);

CREATE INDEX main.haiyaku_provisional_event_group ON haiyaku_provisional_event (book, number);
