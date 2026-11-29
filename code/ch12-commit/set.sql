\set k random(1, 100000)
UPDATE kv SET v = 'abc' WHERE k = :k;
