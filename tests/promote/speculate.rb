def sp_cross(n)
  x = 4611686018427387900
  i = 0
  while i < n
    x = x + 1
    i += 1
  end
  raise ArgumentError, "x=#{x}" if x > 4611686018427387905
  x
end

def sp_rescue(n)
  s = 4611686018427387900
  begin
    n.times { |i| s = s + i }
    raise "big #{s}" if s > 4611686018427387903
  rescue => e
    puts e.message
  ensure
    puts "ensure #{s}"
  end
  s
end

def sp_nested(n)
  t = 0
  a = 0
  while a < n
    b = 0
    while b < n
      t = t + 4611686018427387
      b += 1
    end
    a += 1
  end
  t
end

def sp_mul(k)
  q = 1
  j = 0
  while j < k
    q = q * 3
    j += 1
  end
  q
end

p sp_cross(3)
begin
  sp_cross(10)
rescue ArgumentError => e
  puts e.message
  puts e.backtrace
end
p sp_rescue(10)
p sp_nested(40)
p sp_mul(50)

def sp_tak(x, y, z)
  if y < x
    sp_tak(sp_tak(x - 1, y, z), sp_tak(y - 1, z, x), sp_tak(z - 1, x, y))
  else
    z
  end
end

def sp_fib(n)
  n < 2 ? n : sp_fib(n - 1) + sp_fib(n - 2)
end

def sp_fact(n)
  n < 2 ? 1 : n * sp_fact(n - 1)
end

p sp_tak(12, 6, 0)
p sp_tak(4611686018427387906, 4611686018427387904, 4611686018427387903)
p sp_fib(20)
p sp_fib(4611686018427387904 - 4611686018427387900)
p sp_fact(25)
p sp_fib(-3)
