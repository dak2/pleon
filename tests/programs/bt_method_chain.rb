def bt_quotient(a)
  a / 0
end

def bt_caller(a)
  bt_quotient(a) + 1
end

puts 1
bt_caller(1)
