def masgn_show(label, x)
  puts "#{label}: #{x}"
  x
end

a, b = 1, 2
a, b = b, a
puts a
puts b

c, d = 1
puts c
puts d.nil?

e, f = masgn_show("e", 10), masgn_show("f", 20), masgn_show("g", 30)
puts e + f

xs = [1, 2, 3, 4, 5]
g, h = xs
puts g
puts h
i, j, k = [7]
puts i
puts j.nil?
puts k.nil?

first, *rest = xs
puts first
puts rest.size
puts rest[3]
*init, last = xs
puts init.size
puts last
head, *mid, tail = xs
puts head
puts mid.size
puts mid[0]
puts tail
p1, *p2, p3 = [9]
puts p1
puts p2.size
puts p3.nil?

m, (n, o) = 1, [2, 3]
puts m + n + o

q, *r = 1, 2, 3
puts q
puts r.size
puts r[1]

s, = xs
puts s
t, * = 4, 5
puts t

pairs = [[1, 2], [3, 4]]
(u, v), w = pairs
puts u
puts v
puts w.nil?
(y, z), = []
puts y.nil?
puts z.nil?

arr = [10, 20, 30]
idx = 0
arr[idx], arr[2] = arr[2], arr[idx]
puts arr[0]
puts arr[2]
arr[1], arr[1] = 5, 6
puts arr[1]

hh = { "a" => 1 }
hh["b"], hh["a"] = 2, 3
puts hh["a"]
puts hh["b"]

total = 0
xs.each do |x|
  lo, hi = x, x * 2
  total += lo + hi
end
puts total

fa, fb = 0, 1
10.times { fa, fb = fb, fa + fb }
puts fa
