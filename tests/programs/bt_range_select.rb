def bt_inverse(x)
  1 / x
end

xs = (1..3).select { |i| bt_inverse(i - 2) > 0 }
puts xs.size
