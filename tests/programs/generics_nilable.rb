def nilable_pick(x, c)
  y = c ? x : nil
  puts y.nil?
  z = c ? x : 1
  puts z.nil?
  x
end

def nilable_first(items)
  items.first.nil?
end

puts nilable_pick(1, true)
puts nilable_pick("a", false)
puts nilable_first([1])
puts nilable_first(["a"])

def nilable_hash(x)
  h = {1 => x}
  h[2].nil?
end

puts nilable_hash(1)
puts nilable_hash("a")
