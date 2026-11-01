class Lion
  def roar(n) = n
  def size = 1
  def paws
    yield 4
  end

  private

  def hidden = 0
end

class Hawk
  def roar(s) = 1
  def size = 2
  def paws
    yield 2
  end
  def hidden = 0
end

class Eel
end

def zoo(i) = i == 0 ? Lion.new : Hawk.new
def tank(i) = i == 0 ? Lion.new : Eel.new
def mixed(i) = i == 0 ? Lion.new : i

puts zoo(0).size
zoo(0).roar(1)
tank(1).size
zoo(1).paws { |x| puts x }
zoo(1).hidden
mixed(2).size

class Gull
  def wing = 1
  def tags = [1]
  def cry
    puts "kyaa"
  end
  def flap(n) = n
end

class Crow
  def wing = 1.5
  def tags = ["a"]
  def cry = 1
  def flap(n = 0) = n
end

module Named
  def label = "named"
end

class Droid
  include Named
end

def bird(i) = i == 0 ? Gull.new : Crow.new
def named(i) = i == 0 ? Droid.new : Gull.new
def maybe_gull(i) = i == 0 ? Gull.new : nil
def maybe_gull_crow(i) = i == 0 ? Gull.new : (i == 1 ? Crow.new : nil)

bird(0).wing
bird(0).tags
bird(0).cry
bird(0).flap(1)
named(0).label
maybe_gull(0).wing
maybe_gull_crow(0).wing
