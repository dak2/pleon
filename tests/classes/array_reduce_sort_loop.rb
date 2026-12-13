a = [5, 3, 8, 1]
p a.reduce(0) { |s, x| (s * 31 + x) & 0xffffffff }
p a.inject(10) { |s, x| s - x }
p a.reduce("") { |s, x| s + x.to_s }
b = [[1, 0], [0, 1], [1, 2], [0, 3], [2, 4], [1, 5], [0, 6]]
b.sort! { |x, y| y[0] <=> x[0] }
p b
c = [9, 2, 7, 4, 4, 1, 8, 3, 6, 5, 0]
p c.sort! { |x, y| x <=> y }, c
d = []
p d.sort! { |x, y| x <=> y }
i = 0
loop do
  i += 1
  break if i == 5
end
p i
j = 0
r = loop do
  j += 2
  break j * 10 if j > 6
end
p r
e = Array.new(0, 0)
p e.reduce(7) { |s, x| s + x }
p [1, 2, 3].reduce(0.5) { |s, x| s + x }
p %w[a b c].reduce("<") { |s, x| s + x }
nest = [[1, 2], [3, 4], [5]]
p nest.reduce(0) { |s, r| s + r.reduce(0) { |t, x| t * 10 + x } }
p [1, 2, 3, 4].reduce(0) { |s, x| break s * 100 if x == 3; s + x }
p [1, 2, 3, 4].reduce(0) { |s, x| next s if x.even?; s + x }
def first_big(xs)
  xs.reduce(0) { |s, x| return x if s + x > 5; s + x }
  -1
end
p first_big([1, 2, 3, 4]), first_big([1, 1])
hh = 2**62 / 2
p [hh, hh, hh].reduce(0) { |s, x| s + x }
a2 = [3, 1, 2]
a3 = a2.sort! { |x, y| x <=> y }
a3 << 0
p a2
big = (1..40).map { |i| (i * 7919) % 41 }
p big.sort! { |x, y| y <=> x }
p [4, 2, 9, 1].sort! { 0 }
p [4, 2, 9, 1].sort! { 1 }
p [4, 2, 9, 1].sort! { -1 }
p [[2, :a], [1, :b], [2, :c], [1, :d]].sort! { |x, y| x[0] <=> y[0] }
w = (1..20).to_a
p w.dup.sort! { 0 }, w.dup.sort! { 1 }, w.dup.sort! { -1 }
p [5, -3, 2**40, -2**40, 0].sort! { |x, y| (x - y) * 2**62 }
p [5, -3, 2**40, -2**40, 0].sort! { |x, y| (y - x) * 2**62 }
p [2**70, 3, -2**70, 5].sort! { |x, y| x <=> y }
g = [5, 3, 4, 1, 2]
p g.sort! { |x, y| g << 9 if g.size < 7; x <=> y }
h = [5, 3, 4, 1, 2]
p h.sort! { |x, y| h.pop if h.size > 3; x <=> y }
k = 0
loop do
  k += 1
  next if k < 3
  break
end
p k
def find_loop
  n = 0
  loop do
    n += 1
    return n * 2 if n == 4
  end
end
p find_loop
cnt = 0
begin
  loop do
    cnt += 1
    raise ArgumentError, "cnt=#{cnt}" if cnt == 3
  end
rescue ArgumentError => ex
  p ex.message, cnt
end
si = 0
q = loop do
  si += 1
  raise StopIteration, "x" if si == 3
end
p q
p si
outer = 0
inner_total = 0
loop do
  outer += 1
  t = 0
  loop do
    t += 1
    inner_total += 1
    break if t == outer
  end
  break if outer == 4
end
p outer, inner_total
p (loop { break })
