# Longest Collatz chain below a limit: integer loops and `upto`.
def chain_length(n)
  steps = 1
  while n != 1
    n = n % 2 == 0 ? n / 2 : 3 * n + 1
    steps += 1
  end
  steps
end

best = 0
best_start = 0
1.upto(999_999) do |i|
  len = chain_length(i)
  next if len <= best
  best = len
  best_start = i
end
puts best_start
puts best
