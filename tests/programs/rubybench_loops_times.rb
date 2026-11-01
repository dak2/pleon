# Adapted from ruby/ruby-bench benchmarks/loops-times.rb (MIT, Copyright (c) 2020-present
# Shopify Inc.): one run without the harness, printing what it computes.

# Fix these values for determinism
U = 5
R = 7

u = U
r = R
a = Array.new(10000, 0)

4_000.times do |i|
  4_000.times do |j|
    a[i] += j % u
  end
  a[i] += r
end

result = a[r]
puts result
