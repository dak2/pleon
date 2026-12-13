a = 5
x = if a > 0 then 10 else 20 end
puts x
puts(a > 9 ? 1 : 2)
y = 0
y += 5 unless a == 0
puts y
if a == 1
  z = 1
elsif a == 5
  z = 5
else
  z = 0
end
puts z
unless a < 0
  puts 100
else
  puts 200
end
puts(-a)
