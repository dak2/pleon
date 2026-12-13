def ret_maybe(n)
  if n > 0
    n
  end
end

def at_least_one(n)
  ret_maybe(n)
end

def explicit(n)
  return ret_maybe(n) if n < 10
  n
end

puts at_least_one(2)
puts explicit(3)
puts explicit(12)
puts at_least_one(0)
puts "after"
