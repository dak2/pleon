class Light
  attr_reader :state

  def initialize(state)
    @state = state
  end

  def next_state
    case state
    when :red then :green
    when :green then :yellow
    else :red
    end
  end
end

def sym_or_str(i)
  if i == 0
    :zero
  else
    "many"
  end
end

def color_code(c)
  if c == :red
    1
  elsif c != :green
    3
  else
    2
  end
end

light = Light.new(:red)
4.times do
  puts light.state
  light = Light.new(light.next_state)
end
puts :hello.to_s + "!"
puts "state=#{light.state}"
puts :abc.length
puts :red == :red
puts :red == :blue
names = [:a, :b, :c] #: Array[Symbol]
puts names
puts sym_or_str(0)
puts sym_or_str(1)
puts sym_or_str(0).is_a?(Symbol)
puts color_code(:red) + color_code(:green) + color_code(:blue)
puts :"\0" == :"\0a"
puts :"\0a".length
puts :"a\0" == :"a"
puts :"a\0".length
puts :"foo bar"
puts :"foo bar" == :"foo bar"
none = [] #: Array[Symbol]
first = names.first
missing = none.first
puts first == :a
puts first != :a
puts first == :b
puts missing == :a
puts missing != :a
case first
when :a then puts "is a"
when :b then puts "is b"
else puts "other"
end
case missing
when :a then puts "is a"
else puts "other"
end
puts :a == "a"
puts :a != "a"
