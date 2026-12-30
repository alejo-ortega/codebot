PRAGMA foreign_keys=ON;
CREATE TABLE IF NOT EXISTS projects(id TEXT PRIMARY KEY);
CREATE TABLE IF NOT EXISTS trees(
  root TEXT PRIMARY KEY,
  project TEXT NOT NULL REFERENCES projects ON DELETE CASCADE,
  indexed INTEGER,
  partial INTEGER NOT NULL DEFAULT 1
);
CREATE TABLE IF NOT EXISTS objects(
  id INTEGER PRIMARY KEY,
  key TEXT NOT NULL UNIQUE
);
CREATE TABLE IF NOT EXISTS files(
  root TEXT REFERENCES trees ON DELETE CASCADE,
  path TEXT,
  object INTEGER NOT NULL REFERENCES objects(id),
  language TEXT NOT NULL,
  component TEXT,
  lines INTEGER,
  size INTEGER,
  mtime INTEGER,
  stamp TEXT,
  PRIMARY KEY(root,path)
);
CREATE INDEX IF NOT EXISTS file_object ON files(object);
CREATE TABLE IF NOT EXISTS symbols(
  object INTEGER REFERENCES objects(id) ON DELETE CASCADE,
  name TEXT NOT NULL, kind TEXT NOT NULL, start INTEGER, end INTEGER, parent TEXT,
  qualified TEXT NOT NULL,
  terms TEXT
);
CREATE INDEX IF NOT EXISTS symbol_object ON symbols(object);
CREATE INDEX IF NOT EXISTS symbol_name ON symbols(name);
CREATE INDEX IF NOT EXISTS symbol_qualified ON symbols(qualified);
CREATE VIRTUAL TABLE IF NOT EXISTS symbol_search USING fts5(
  qualified,
  content='symbols',
  content_rowid='rowid',
  tokenize='trigram case_sensitive 1',
  detail='none'
);
DROP TRIGGER IF EXISTS symbols_ai;
CREATE TRIGGER IF NOT EXISTS symbols_ad AFTER DELETE ON symbols BEGIN
  INSERT INTO symbol_search(symbol_search,rowid,qualified) VALUES('delete',old.rowid,old.qualified);
END;
CREATE TRIGGER IF NOT EXISTS symbols_au AFTER UPDATE ON symbols BEGIN
  INSERT INTO symbol_search(symbol_search,rowid,qualified) VALUES('delete',old.rowid,old.qualified);
  INSERT INTO symbol_search(rowid,qualified) VALUES(new.rowid,new.qualified);
END;
DROP VIEW IF EXISTS definitions;
CREATE VIEW definitions AS
  SELECT root,path,language,name,kind,start,end,parent,qualified,terms
  FROM files JOIN symbols USING(object)
  UNION ALL
  SELECT root,path,language,component,'component',1,lines,NULL,component,NULL
  FROM files WHERE component IS NOT NULL;
CREATE TABLE IF NOT EXISTS imports(
  object INTEGER REFERENCES objects(id) ON DELETE CASCADE,
  specifier TEXT NOT NULL,
  PRIMARY KEY(object,specifier)
);
CREATE TABLE IF NOT EXISTS facts(
  object INTEGER REFERENCES objects(id) ON DELETE CASCADE,
  kind TEXT NOT NULL,
  specifier TEXT NOT NULL,
  leaf TEXT NOT NULL,
  alias TEXT NOT NULL,
  qualifier TEXT NOT NULL,
  flags TEXT NOT NULL,
  line INTEGER NOT NULL,
  PRIMARY KEY(object,kind,specifier,leaf,alias,qualifier,flags,line)
);
PRAGMA user_version=7;
