def ir_two(n)
  a = Array.new(n, 1)
  b = Array.new(2, 0)
  i = 0
  total = 0
  while i < a.size
    b[b.size] = a[i] + i
    b[i + 5] = i if i == 2
    a[i] = b.size
    total += a[i] + b[-1].to_i
    i += 1
  end
  total * 1000 + b.size
end

def ir_from_end(a)
  total = 0.0
  i = -a.size
  while i < a.size
    total = total * 2 + a[i]
    i += 1
  end
  total
end

def ir_or(a, n)
  i = -n
  while i < n + 2
    a[i] ||= i
    i += 1
  end
  total = 0
  a.each { |x| total += x if x }
  total * 100 + a.size
end

def ir_at(a, n)
  total = 0
  i = -n
  while i < n
    total = total * 3 + (a[i] || 7)
    i += 1
  end
  total
end

def ir_reverse(n)
  q = Array.new(n) { |i| i }
  i = 0
  j = n - 1
  while i < j
    t = q[i]
    q[i] = q[j]
    q[j] = t
    i += 1
    j -= 1
  end
  q[0] * 100 + q[-1]
end

puts ir_two(6)
puts ir_from_end([1.5, 2.5, 4.0])
puts ir_or([nil, 1, nil, 3], 4)
puts ir_at([2, 4, 6], 5)
puts ir_reverse(9)
