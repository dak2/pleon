def au_shrink(a)
  a.pop
  10
end

def au_bump(a, i)
  a[i] = a[i] + 1
  a[i] * 100 + a.size
end

def au_min(a, i, m)
  a[i] = a[i] - 1
  if a[i] < m
    m = a[i] + 0
  end
  m
end

def au_nested(a, b)
  i = 0
  hits = 0
  while i < b.size
    a[b[i]] = a[b[i]] - 1
    if a[b[i]] == 0
      hits += 1
    end
    b[i] = b[i] * 2
    i += 1
  end
  hits * 1000 + a.sum + b.sum
end

def au_alias_write(a)
  c = a
  a[1] = a[1] + 5
  c[1] = 100
  a[1]
end

a = [1, 2, 3]
a[2] = a[2] + au_shrink(a)
p a
b = [1, 2, 3]
b[-1] = b[-1] + 10
b[0] = (b[0] + 1)
p b
p au_bump([5, 6, 7], 1)
p au_bump([5, 6, 7], -3)
p au_min([5, 6, 7], 1, 9)
p au_min([5, 6, 7], -1, 3)
p au_nested([1, 2, 1, 3], [0, 2, 1, 2])
p au_alias_write([1, 2, 3])
f = [1.5, 2.5]
f[0] = f[0] * 2.0
p f[0] + f[1]
s = ["a", "b"]
s[1] = s[1] + "c"
p s[1].size
big = [4611686018427387903, 1]
big[0] = big[0] + 1
p big[0]
big[0] = big[0] - 1
p big[0] + big[1]
m = [0, 0, 0]
k = 0
while k < 3
  m[k] = m[k] + k
  m[k] = m[k] * 3
  k += 1
end
p m
