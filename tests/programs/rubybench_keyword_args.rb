# Adapted from ruby/ruby-bench benchmarks/keyword_args.rb (MIT, Copyright (c) 2020-present
# Shopify Inc.): one run without the harness, printing what it computes.

def add(left:, right:)
  left + right
end

sum = 0
500_000.times do |i|
  sum += add(left: 1, right: 0)
  sum += add(left: 1, right: 1)
  sum += add(left: 1, right: 9)
end
puts sum
