def grow(h)
  i = 10
  while i < 40
    h[i] = i
    i += 1
  end
  1
end

def shrink(a)
  a.pop
  10
end

h = { 1 => 5 }
h[1] += grow(h)
puts h.fetch(1)
puts h.size

a = [1, 2, 3]
a[2] += shrink(a)
puts a
b = [1, 2, 3]
b[-1] += 10
b[0] += 1
puts b
