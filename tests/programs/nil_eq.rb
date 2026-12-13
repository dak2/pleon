a = [1, 2]
h = { "k" => "v" }
s = { :a => :b }
puts a[0] == 1
puts a[5] == 1
puts a[5] != 1
puts h["k"] == "v"
puts h["z"] != "v"
puts s[:a] == :b
x = a[1]
puts x == 2
