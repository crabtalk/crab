-- What a session did on a site in one UTC day, kept by a trigger as hits arrive. `first` and `last` are its earliest and latest hit and `landing` its earliest page view, each as the hit's `at * 2^31 + id`, which sorts hits by time.
CREATE TABLE spans (
    day INTEGER NOT NULL,
    domain TEXT NOT NULL,
    visitor TEXT NOT NULL,
    session TEXT NOT NULL,
    first INTEGER NOT NULL,
    last INTEGER NOT NULL,
    landing INTEGER,
    PRIMARY KEY (day, domain, visitor, session)
) WITHOUT ROWID;

INSERT INTO spans
SELECT at - at % 86400, domain, visitor, session, min((at << 31) + id), max((at << 31) + id),
       min((at << 31) + id) FILTER (WHERE kind = 'view')
FROM hits GROUP BY 1, 2, 3, 4;

CREATE TRIGGER hits_spans AFTER INSERT ON hits BEGIN
    INSERT INTO spans VALUES (
        new.at - new.at % 86400, new.domain, new.visitor, new.session,
        (new.at << 31) + new.id, (new.at << 31) + new.id,
        CASE WHEN new.kind = 'view' THEN (new.at << 31) + new.id END
    )
    ON CONFLICT DO UPDATE SET
        first = min(first, excluded.first),
        last = max(last, excluded.last),
        landing = COALESCE(min(landing, excluded.landing), landing, excluded.landing);
END;
