xs = [1, 2, 3]
ys = [*xs]
ys << 4
p xs, ys
p [*0..4]
p [*1...3]
r = 2..5
p [*r]
d, e = *xs
p d, e
