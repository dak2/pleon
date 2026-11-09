def fa_grow(n)
  a = Array.new(4, 1)
  k = 0
  while k < n
    i = 0
    while i < 4
      a[i] = a[i] * 3
      i += 1
    end
    k += 1
  end
  a
end

def fa_mixed(n)
  a = Array.new(3, 0)
  a[1] = 4611686018427387904
  s = 0
  i = 0
  while i < n
    s = s + a[i % 3]
    i += 1
  end
  s
end

def fa_push(n)
  a = []
  i = 0
  while i < n
    a << i * 1537228672809129301
    i += 1
  end
  a[a.size - 1] + a[0]
end

p fa_grow(3)
p fa_grow(40)
p fa_mixed(7)
p fa_push(4)
