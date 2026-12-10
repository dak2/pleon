def pr_pow2(n) = n == 0 ? 1 : pr_pow2(n - 1) * 2
def pr_fib(n) = n < 2 ? n : pr_fib(n - 1) + pr_fib(n - 2)
def pr_grow(a, b) = a > 100 ? b : pr_grow(a + 1, b * 3 + pr_grow(a + 50, b))
def pr_neg(n) = n <= -3 ? n : pr_neg(n - 1) - pr_neg(n - 2)
def pr_tak(x, y, z) = y < x ? pr_tak(pr_tak(x - 1, y, z), pr_tak(y - 1, z, x), pr_tak(z - 1, x, y)) : z
def pr_fact(n) = n <= 1 ? 1 : n * pr_fact(n - 1)

def pr_q(n, t)
  return nil if t == 0
  return t * t if n == 0
  r = pr_q(n - 1, t)
  return r if r
  n
end

def pr_tri(n) = n < 3 ? n + 4611686018427387900 : pr_tri(n - 1) + pr_tri(n - 2) + pr_tri(n - 3)
def pr_fib_big(n) = n < 2 ? n + 4611686018427387900 : pr_fib_big(n - 1) + pr_fib_big(n - 2)

def pr_loud(n)
  return 0 if n == 0
  puts n
  pr_loud(n - 1) + 1
end

puts pr_pow2(10)
puts pr_pow2(62)
puts pr_pow2(63)
puts pr_pow2(70)
puts pr_fib(25)
puts pr_grow(0, 1)
puts pr_grow(60, 4611686018427387903)
puts pr_neg(5)
puts pr_tak(12, 6, 0)
puts pr_fact(30)
puts pr_loud(2)
puts pr_q(3, 1 << 40)
p pr_q(3, 0)
puts pr_tri(20)
puts pr_fib_big(22)
