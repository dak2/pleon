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

def pr_ack(m, n) = m == 0 ? n + 1 : (n == 0 ? pr_ack(m - 1, 1) : pr_ack(m - 1, pr_ack(m, n - 1)))
def pr_odd(n) = n == 0 ? 0 : (n & 1 == 0 ? pr_odd(n - 1) + 1 : pr_odd(n - 1) + 2)
def pr_neg_pow(n) = n == 0 ? -1 : pr_neg_pow(n - 1) * 2
def pr_up(n) = n == 0 ? 4611686018427387900 : pr_up(n - 1) + 1
def pr_down(n) = n == 0 ? -4611686018427387902 : pr_down(n - 1) - 1
def pr_paths(r, c) = (r == 0 || c == 0) ? 1 : pr_paths(r - 1, c) + pr_paths(r, c - 1)

def pr_loop(n)
  return n if n < 2
  i = 0
  s = 0
  while i < 3
    s += i
    i += 1
  end
  pr_loop(n - 1) + pr_loop(n - 2) + s
end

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
puts pr_ack(2, 3)
puts pr_odd(9)
puts pr_paths(8, 7)
puts pr_loop(15)
puts pr_ack(3, 5)
puts pr_neg_pow(61)
puts pr_neg_pow(62)
puts pr_neg_pow(63)
puts pr_neg_pow(64)
puts pr_up(3)
puts pr_up(4)
puts pr_up(30)
puts pr_down(2)
puts pr_down(3)
puts pr_down(30)
