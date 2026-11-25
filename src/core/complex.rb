class Complex
  def self.polar(r, theta)
    half = Math::PI / 2
    axis = theta == 0.0 || theta == half || theta == Math::PI || theta == Math::PI + half
    if r.is_a?(Integer)
      # Not converted to Float: CRuby keeps an Integer part there.
      if axis || r == 0
        raise NotImplementedError, "Complex.polar of an Integer magnitude on an axis is not supported yet"
      end
      f = r.to_f
    else
      f = r
    end
    if f == 0.0 || theta == 0.0
      real = f
      imaginary = 0.0
    elsif theta == Math::PI
      real = -f
      imaginary = 0.0
    elsif theta == half
      real = 0.0
      imaginary = f
    elsif theta == Math::PI + half
      real = 0.0
      imaginary = -f
    else
      real = f * Math.cos(theta)
      imaginary = f * Math.sin(theta)
    end
    Complex.new(real, imaginary)
  end

  def initialize(real, imaginary)
    @real = real
    @imaginary = imaginary
  end

  attr_reader :real, :imaginary

  def +(o)
    Complex.new(@real + o.real, @imaginary + o.imaginary)
  end

  def -(o)
    Complex.new(@real - o.real, @imaginary - o.imaginary)
  end

  def *(o)
    Complex.new(
      product(@real, o.real) - product(@imaginary, o.imaginary),
      product(@real, o.imaginary) + product(@imaginary, o.real)
    )
  end

  def conjugate
    Complex.new(@real, -@imaginary)
  end

  def abs
    if @real == 0.0
      @imaginary.abs
    elsif @imaginary == 0.0
      @real.abs
    else
      Math.hypot(@real, @imaginary)
    end
  end

  def arg
    Math.atan2(@imaginary, @real)
  end

  def to_s
    magnitude = @imaginary.abs.to_s
    sign = @imaginary < 0.0 || @imaginary == 0.0 && 1.0 / @imaginary < 0.0 ? "-" : "+"
    star = @imaginary - @imaginary == 0.0 ? "" : "*"
    "#{@real}#{sign}#{magnitude}#{star}i"
  end

  def inspect
    "(#{to_s})"
  end

  private

  # Not a plain `a * b`: CRuby makes zero times Infinity zero.
  def product(a, b)
    if b == 0.0 && a != 0.0
      unit(a) * b
    elsif a == 0.0 && b != 0.0
      a * unit(b)
    else
      a * b
    end
  end

  def unit(v)
    if v < 0.0
      -1.0
    elsif v > 0.0
      1.0
    else
      v
    end
  end
end
