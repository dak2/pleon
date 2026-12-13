[0, 1, 2].each do |i|
  x = 7
  x = 2.5 if i == 1
  x = 2**70 if i == 2
  y = 3
  y = 0.5 if i == 0
  p x + y, x - y, x * y, x / y, x < y, x == y
  p 2 * x, 1.5 + x, x + 1, x * 0.5
end
[0, 14].each do |color|
  level0, level1 = [[-0.12, 0.40], [0.00, 0.68]][color % 2]
  level0 = level1 = 0 if color >= 0x0e
  y = (level1 + level0) * 0.5
  s = (level1 - level0) * 0.5
  p y, s
end
g = [1, 2.5] #: Array[Integer | Float]
h = { a: 1, b: 2.5 } #: Hash[Symbol, Integer | Float]
x = 7
x = 2.5 if g.size == 2
p 1 + g[0], 1.5 * g[1], 1 < g[1], x - g[0]
p 10 - h[:a], 2.5 + h[:b], x * h[:b]
p 1 + g.first, 1.5 + g.last
begin
  p 1 + g[9]
rescue TypeError => e
  puts e.message
end
begin
  p 1.5 < h[:c]
rescue ArgumentError => e
  puts e.message
end
