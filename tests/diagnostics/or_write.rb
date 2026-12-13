class OrWriteBox
  def initialize
    @count = 0
  end

  def bump = @count ||= 1
end

ints = [1, 2]
ints[0] ||= 3
sizes = { "a" => 1.5 }
sizes["b"] ||= 2.5
names = { 1 => "a" }
names[2] ||= 3
p OrWriteBox.new.bump
