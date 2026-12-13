def brv_each_value
  yield 1
  yield 2
end

def brv_first_even
  brv_each_value { |x| return x if x.even?; x }
  0
end

def brv_always
  brv_each_value { |x| return x * 10 }
end

puts brv_first_even
puts brv_always
