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

def fa_const(n)
  a = [1, 2, 3]
  s = 0
  i = 0
  while i < n
    s = s + a[i % 3]
    i += 1
  end
  s
end

def fa_take(a)
  a[0] = 4611686018427387904
end

def fa_passed(n)
  a = [1, 2, 3]
  fa_take(a)
  s = 0
  i = 0
  while i < n
    s = s + a[i % 3]
    i += 1
  end
  s
end

def fa_aliased(n)
  a = [1, 2, 3]
  b = n > 0 ? a : [0]
  b[0] = 4611686018427387904
  s = 0
  i = 0
  while i < n
    s = s + a[i % 3]
    i += 1
  end
  s
end

def fa_closure(n)
  a = [1, 2, 3]
  f = -> { a[0] = 4611686018427387904 }
  f.call
  s = 0
  i = 0
  while i < n
    s = s + a[i % 3]
    i += 1
  end
  s
end

def fa_padded(n)
  a = [4] #: Array[Integer?]
  a[3] = 2
  s = 0
  i = 0
  while i < n
    v = a[i % 4]
    s = s + 1 if v.nil?
    i += 1
  end
  s
end

def fa_nilable(n)
  a = [1, nil, 3] #: Array[Integer?]
  s = 0
  i = 0
  while i < n
    v = a[i % 3]
    s = s + (v || 0)
    i += 1
  end
  s
end

def fa_returned(n)
  a = [1, 2, 3]
  s = 0
  i = 0
  while i < n
    s = s + a[i % 3]
    i += 1
  end
  [a, s]
end

p fa_const(7)
p fa_passed(5)
p fa_aliased(5)
p fa_closure(5)
p fa_padded(8)
p fa_nilable(5)
p fa_returned(4)

tally = Array.new(100, 0)
100.times do |i|
  100.times do |j|
    tally[i] = tally[i] + j % 5
  end
end
p tally[7]
