n = ARGV.size
h = true
h &= n > 2
p h
h |= n == 0
p h
x = n > 3
p(true ^ x, x ^ x, true & true, false | x)
k = 0
y = ((k += 1) > 5) & ((k += 1) > 0)
p [y, k]
