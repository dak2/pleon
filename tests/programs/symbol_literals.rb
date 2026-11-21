def sym_show(t)
  puts t
  p t
  puts "k=#{t}"
  puts t.inspect
  h = { t => 1 }
  puts h[t]
  a = [t, :x]
  puts a.size
  puts t == :a
  puts t.is_a?(Symbol)
  u = t
  u = :z if u == :b
  puts u
  t
end
puts sym_show(:a)
puts sym_show(:b)

# (:a | :b t) -> String
def w(t)
  case t
  when :a then "a"
  when :b then "b"
  else raise "unknown"
  end
end
puts w(:a)
puts w(:b)

# ((:a | :b)? t) -> String
def opt(t)
  t.to_s
end
puts opt(:a)
puts opt(nil)

# (Array[:a | :b] xs) -> Integer
def list(xs)
  xs.size
end
puts list([:a, :b])

# (Hash[:a | :b, Integer] h) -> Integer
def tbl(h)
  h[:a].to_i
end
puts tbl({ a: 1 })

# (Array[:a | :b] xs) -> bool
def same(xs)
  xs == [:a]
end
puts same([:a])
