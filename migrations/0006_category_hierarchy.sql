-- Two-level category hierarchy (parent_id = NULL for top-level 大类, non-NULL for 小类)
-- is_favorite = 1 marks 常用类别
ALTER TABLE categories ADD COLUMN parent_id INTEGER REFERENCES categories(id) ON DELETE SET NULL;
ALTER TABLE categories ADD COLUMN is_favorite INTEGER NOT NULL DEFAULT 0;
CREATE INDEX IF NOT EXISTS idx_categories_parent_id ON categories(parent_id);
