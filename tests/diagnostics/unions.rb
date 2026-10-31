def maybe(n)
  n
end

def needs_int(n)
  n
end

puts maybe("s")
x = maybe(1)
puts x + 1
puts needs_int(maybe(2))
if maybe(3)
  puts 1
end
x = "s"
puts "#{x}"
