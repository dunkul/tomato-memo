-- 배포한 뒤에는 이 파일을 고치지 않는다. 바꿀 것이 있으면 새 마이그레이션을 추가한다.

CREATE TABLE notes (
  id          TEXT PRIMARY KEY,
  content     TEXT    NOT NULL DEFAULT '',
  color       TEXT    NOT NULL DEFAULT 'yellow',
  revision    INTEGER NOT NULL DEFAULT 1,
  created_at  INTEGER NOT NULL,
  updated_at  INTEGER NOT NULL,
  deleted_at  INTEGER
);

CREATE TABLE note_windows (
  note_id       TEXT PRIMARY KEY REFERENCES notes(id) ON DELETE CASCADE,
  x             INTEGER NOT NULL,
  y             INTEGER NOT NULL,
  width         REAL    NOT NULL,
  height        REAL    NOT NULL,
  is_visible    INTEGER NOT NULL DEFAULT 1,
  is_collapsed  INTEGER NOT NULL DEFAULT 0,
  always_on_top INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE settings (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
);
