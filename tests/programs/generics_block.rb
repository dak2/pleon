def gblock_count(items)
  n = 0
  items.each { |x| n += 1 if yield(x) }
  n
end

def gblock_fold(items, init)
  acc = init
  items.each { |x| acc = yield(acc, x) }
  acc
end

def gblock_map(items)
  out = [] #: Array[U]
  items.each { |x| out << yield(x) }
  out
end

def gblock_first(items)
  items.each { |x| return x if yield(x) }
  items.fetch(0)
end

ints = [1, 0, 1, 5]
floats = [1.5, 2.5]
puts gblock_count(ints) { |x| x == 1 }
puts gblock_count(floats) { |x| x > 2.0 }
puts gblock_fold(ints, 0) { |acc, x| acc + x * 2 }
puts gblock_fold(floats, "") { |acc, x| acc + x.to_s }
puts gblock_map(ints) { |x| x * 1.5 }.size
puts gblock_map(floats) { |x| x.to_s }.fetch(1)
puts gblock_first(ints) { |x| x > 1 }
seen = 0
puts gblock_count(ints) { |x| seen += x; x > 0 }
puts seen
found = gblock_count(ints) do |x|
  break 99 if x == 5
  true
end
puts found
