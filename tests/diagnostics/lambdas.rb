f = ->(x) { x * 2 }
g = ->(x) { x } #: ^(Integer, Integer) -> Integer
h = ->(x) { x.to_s } #: ^(Integer) -> Integer
k = -> { return 1 }
sq = ->(x) { x * x } #: ^(Integer) -> Integer
sq.call("a")
sq.call(1, 2)
y = nil #: Integer?
clear = -> { y = nil }
y = 5
if y
  clear.call
  puts y + 1
end
