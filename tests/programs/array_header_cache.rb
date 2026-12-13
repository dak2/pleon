def hc_alias(n)
  a = Array.new(n, 1)
  b = [a][0]
  i = 0
  total = 0
  while i < a.size
    total += a[i]
    b[i] = i * 2
    total += a[i]
    b << i if i < 3
    b[a.size] = 5 if i == 1
    i += 1
  end
  total * 1000 + a.size
end

def hc_shift(n)
  a = Array.new(n) { |i| i + 1 }
  total = 0
  i = 0
  while i < a.size
    total += a[i] * 10
    total += a.shift || 0
    total += a.pop || 0
    i += 1
  end
  total * 100 + a.size
end

def hc_nested(n)
  rows = Array.new(n) { |i| Array.new(n, i) }
  total = 0
  i = 0
  while i < n
    row = rows[i]
    j = 0
    while j < row.size
      row[j] = row[j] + j
      total += row[j]
      rows[0] << 5 if i == 0 && j < 2
      rows[0][0] += 1
      j += 1
    end
    total += row.size
    i += 1
  end
  total * 100 + rows[0].size
end

def hc_each(n)
  a = Array.new(n, 2)
  total = 0
  a.each do |x|
    total += x
    a << 3 if a.size < n + 4
  end
  total * 100 + a.size
end

def hc_negative(n)
  a = Array.new(n) { |i| i * i }
  total = 0
  k = 1
  while k <= a.size
    total += a[-k]
    a[-k] = k
    k += 1
  end
  total * 1000 + a[0] + a[-1]
end

def hc_nil(a, n)
  total = 0
  i = 0
  while i < n
    if a
      total += a[i] + a.size
    end
    i += 1
  end
  total
end

puts hc_alias(6)
puts hc_shift(9)
puts hc_nested(4)
puts hc_each(3)
puts hc_negative(7)
puts hc_nil(nil, 3)
puts hc_nil([4, 5, 6], 3)
