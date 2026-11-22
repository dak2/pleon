xs = [1]
ys = [2, 3]
p xs + ys
p ys * 2
n = 3
p xs * n
p [1, nil].include?(nil)
p [1, nil].include?(1)
p [1, nil].include?(2)
p ["a", nil].include?("a")
a = [1, 2, 3]
a[0, 1] = a
p a
b = [1, 2, 3]
b[5, 0] = [9]
p b
c = [1, 2]
c[4, 1] = [7, 8]
p c
d = [1, 2, 3]
d[1, 0] = []
p d
e = [1, 2, 3, 4]
e[1, 2] = e
p e
f = [1, 2, 3]
f[1, 5] = [9]
p f
p f.rotate!(1)
p f.rotate!(-1)
p [1, 2, 3].rotate!(4)
g = [1, 2, 3, 4, 5]
h = g.slice!(1, 2)
p h
p g
p g[1, 1]
