xs = [1, 2, 3]
begin
  puts xs.fetch(5)
rescue IndexError => e
  puts e.message
end
h = { "a" => 1 }
begin
  puts h.fetch("b")
rescue KeyError => e
  puts e.message
end
puts h.fetch("a")

begin
  n = 4
  puts 1 / 0
rescue ZeroDivisionError => z
  puts z.message
end
m = 9
puts m
