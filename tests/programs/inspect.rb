class Money
  def initialize(cents)
    @cents = cents
  end

  def inspect
    "#<Money #{@cents}>"
  end
end

p 42
p(-7)
p 1.5
p 1.0e20
p true
p false
p nil
p "tab\there \"quoted\" \\ #{1}"
p "\e[0m\u0001"
p "#{"\#{x}"} #$ #@ #"
p :sym
p :"two words"
p :empty?
p :+
p [1, 2, 3]
p ["a", "b"]
p [:x, :y]
p [1.5, 2.0]
p [true, false]
p [[1], [2, 3]]
p []
p({ a: 1, b: 2 })
p({ "b" => 2 })
p({ 1 => "one" })
p({ "x y": 1, ok?: 2 })
p 1..3
p (1...3)
p Money.new(250)
x = p 5
puts x + 1
p
puts 7.inspect
puts "q".inspect
puts [1].first.inspect
m = [1]
p m[1]
p m[0]
puts Money.new(3).inspect
