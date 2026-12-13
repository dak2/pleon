def bt_twice
  yield 1
  yield 0
end

bt_twice { |x| puts 1 / x }
