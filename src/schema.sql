PRAGMA foreign_keys=ON;
CREATE TABLE IF NOT EXISTS projects(id TEXT PRIMARY KEY);
CREATE TABLE IF NOT EXISTS trees(
  root TEXT PRIMARY KEY,
  project TEXT NOT NULL REFERENCES projects ON DELETE CASCADE,
  indexed INTEGER
);
CREATE TABLE IF NOT EXISTS objects(hash TEXT PRIMARY KEY);
CREATE TABLE IF NOT EXISTS files(
  root TEXT REFERENCES trees ON DELETE CASCADE,
  path TEXT,
  hash TEXT NOT NULL REFERENCES objects,
  language TEXT NOT NULL,
  component TEXT,
  lines INTEGER,
  PRIMARY KEY(root,path)
);
CREATE INDEX IF NOT EXISTS file_hash ON files(hash);
CREATE TABLE IF NOT EXISTS symbols(
  hash TEXT REFERENCES objects ON DELETE CASCADE,
  name TEXT NOT NULL, kind TEXT NOT NULL, start INTEGER, end INTEGER, parent TEXT
);
CREATE INDEX IF NOT EXISTS symbol_hash ON symbols(hash);
CREATE VIEW IF NOT EXISTS definitions AS
  SELECT root,path,language,name,kind,start,end,parent,coalesce(parent||'.','')||name AS qualified
  FROM files JOIN symbols USING(hash)
  UNION ALL
  SELECT root,path,language,component,'component',1,lines,NULL,component
  FROM files WHERE component IS NOT NULL;
CREATE TABLE IF NOT EXISTS imports(
  hash TEXT REFERENCES objects ON DELETE CASCADE,
  specifier TEXT NOT NULL,
  PRIMARY KEY(hash,specifier)
);
-- The imports cache is additive. Older readers can safely ignore it.
PRAGMA user_version=2;
