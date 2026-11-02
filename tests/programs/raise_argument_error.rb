def bt_check(x)
  raise ArgumentError, "bad: #{x}" if x < 0
  x
end

puts bt_check(1)
bt_check(-1)
