names = ["a", "b"]
first = names[0]
missing = names[5]
puts "x#{first}y"
puts "x#{missing}y"
puts "#{missing}"
puts "#{names[1]}".frozen?
if missing
  puts "never #{missing}"
else
  puts "none #{missing}!"
end
name = names[0]
if name
  puts "narrowed #{name}"
end
puts "lit #{nil}|#{first}"
puts "#{nil}"
syms = [:k]
sym = syms[0]
puts "s=#{sym} t=#{syms[3]}!"
h = { "a" => "b" }
puts "[#{h["a"]}|#{h["z"]}]"
nums = [7, nil]
n = nums[0]
m = nums[1]
puts "n=#{n} m=#{m} #{n}#{m}"
copy = "#{missing}"
copy << "z"
puts copy
puts copy.frozen?
