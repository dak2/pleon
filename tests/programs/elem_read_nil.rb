xs = [1, 2]
ys = [xs[0], xs[5]]
ys << nil
p ys
p [xs[5], nil]
p [xs[5], "a"]
p [0, 7].map { |j| xs[j] }
zs = Array.new(3) { |k| xs[k] }
p zs
