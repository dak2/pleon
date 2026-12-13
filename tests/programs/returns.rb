def sign(n)
  if n < 0
    return -1
  elsif n == 0
    return 0
  else
    return 1
  end
end

def first_multiple(n, k)
  i = 1
  while true
    return i if i % k == 0 && i >= n
    i += 1
  end
  0
end

def clamp(n)
  m = if n > 10
    return 10
  else
    n
  end
  m
end

def log_positive(n)
  return if n <= 0
  puts n
end

puts sign(-5)
puts sign(0)
puts sign(7)
puts first_multiple(10, 3)
puts clamp(42)
puts clamp(4)
log_positive(-1)
log_positive(3)
