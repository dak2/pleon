def scaled(x)
  (x * 100).to_i
end

def half(x)
  x / 2
end

puts scaled(3)
puts scaled(0.04)
puts half(7)
puts half(7.0)

x = 1
steps = 0
while x < 3
  x += 0.5
  steps += 1
end
puts steps
puts x
puts x > 2

y = 2
y -= 0.25 if steps > 1
puts half(y)
p [y, half(2), x * 1e100]
big = 1e300
big = 1 if steps < 0
puts big
puts big * 10
puts big.is_a?(Float)
puts y.is_a?(Integer)
case y
when Integer then puts "int"
when Float then puts "float"
end
puts y == 1.75
zero = 1
zero = 0.0 if steps > 0
puts zero
puts zero + 1
neg = 1
neg = 0.0 * -1.0 if steps > 0
puts neg
inf = 1
inf = 1e300 * 1e300 if steps > 0
puts inf
nan = 1
nan = inf * 0 if steps > 0
puts nan
