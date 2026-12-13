xs = [1, 2]
xs[1] = 5
puts xs.last
xs[4] = 9
puts xs.size
p xs
p xs[2]
puts xs[3] == 1
ys = xs.dup
puts xs == ys
ys[2] = 7
p ys
puts xs == ys
puts xs.pop
p xs.pop
p xs
xs.reverse!
p xs
puts xs
p xs.shift
p xs
