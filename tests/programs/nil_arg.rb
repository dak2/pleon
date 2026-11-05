def arg_maybe(n)
  if n > 0
    n
  end
end

def arg_twice(n)
  n * 2
end

puts arg_twice(arg_maybe(2))
puts arg_twice(arg_maybe(0))
puts "after"
