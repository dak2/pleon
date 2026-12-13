# Not literal arguments: release LLVM would fold the loops away.
# Not while loops: their operands are already fixnums, so no tag check precedes the exit.
def or_add(n, x, y)
  n == 0 ? x : or_add(n - 1, x + y, y)
end

def or_add_rev(n, x, y)
  n == 0 ? x : or_add_rev(n - 1, y + x, y)
end

def or_add_lit(n, x)
  n == 0 ? x : or_add_lit(n - 1, x + 5)
end

def or_add_cnt(n, x)
  n == 0 ? x : or_add_cnt(n - 1, x + n)
end

def or_sub(n, x, y)
  n == 0 ? x : or_sub(n - 1, x - y, y)
end

def or_sub_rev(n, x, y)
  n == 0 ? x : or_sub_rev(n - 1, y - x, y)
end

def or_sub_lit(n, x)
  n == 0 ? x : or_sub_lit(n - 1, 5 - x)
end

def or_double(n, x)
  n == 0 ? x : or_double(n - 1, x + x)
end

# Not an affine accumulator: LSR would rebuild it as an induction variable.
def or_xor(n, x)
  n == 0 ? x : or_xor(n - 1, (x ^ n) + 1000003)
end

def or_xor_rev(n, x, y)
  n == 0 ? x : or_xor_rev(n - 1, y + (x ^ n), y)
end

def or_sum(n, x, y)
  n == 0 ? x : or_sum(n - 1, x + y + n, y)
end

k = ARGV.size
big = 4611686018427387800 + k
puts or_add(10 + k, big, 20 + k)
puts or_add_rev(10 + k, big, 20 + k)
puts or_add_lit(30 + k, big)
puts or_add_cnt(10 + k, big)
puts or_sub(10 + k, 20 + k - big, 20 + k)
puts or_sub_rev(10 + k, 20 + k - big, 20 + k)
puts or_sub_lit(30 + k, big)
puts or_double(3 + k, big)
puts or_sum(10 + k, big, 20 + k)
puts or_xor(10 + k, big)
puts or_xor_rev(10 + k, big, 20 + k)
