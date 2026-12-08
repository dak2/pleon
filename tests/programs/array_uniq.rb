a = [3, 1, 3, 2, 1]
p a.uniq { |x| x % 2 }
p a.uniq { |x| x }
c = ["a", "bb", "c"]
p c.uniq { |s| s.size }
